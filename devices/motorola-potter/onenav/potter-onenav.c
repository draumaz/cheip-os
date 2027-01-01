// SPDX-License-Identifier: GPL-2.0-only
// Moto G5 Plus (potter) front touch button, Linux 7.1 msm8953.
// The secure firmware owns SPI8. Use only its OneNav interface.
#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt
#include <dt-bindings/clock/qcom,gcc-msm8953.h>
#include <linux/clk-provider.h>
#include <linux/clk.h>
#include <linux/delay.h>
#include <linux/elf.h>
#include <linux/firmware.h>
#include <linux/firmware/qcom/qcom_scm.h>
#include <linux/firmware/qcom/qcom_tzmem.h>
#include <linux/fs.h>
#include <linux/gpio/consumer.h>
#include <linux/gpio/machine.h>
#include <linux/input.h>
#include <linux/interrupt.h>
#include <linux/kthread.h>
#include <linux/miscdevice.h>
#include <linux/mm.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_platform.h>
#include <linux/platform_device.h>
#include <linux/pm_runtime.h>
#include <linux/sizes.h>
#include <linux/suspend.h>
#include <linux/wait.h>

#include "onenav.h"

#define QSEE_APP_ID 0xee01
#define ONENAV_ENABLE _IO('N', 8)

struct nav {
	struct qcom_tzmem_pool *pool;
	u8 *msg;
	struct clk_bulk_data clks[5];
	struct platform_device *pdev, *gpu;
	struct file *owner;
	u32 id;
	struct gpio_desc *power, *reset, *irq_line;
	unsigned long old_rate;
	int irq;
	struct task_struct *worker;
	wait_queue_head_t wait;
	u32 config[18];
	struct input_dev *input;
	struct mutex session_lock;
	struct notifier_block pm;
	bool opened, suspended, clocked, active;
};

static struct nav button;
module_param_named(active, button.active, bool, 0444);
MODULE_PARM_DESC(active, "Gesture service active");

static int nav_feature(enum qcom_onenav_op op, u32 *version)
{
	struct qcom_onenav_result r;
	int ret;

	ret = qcom_scm_potter_onenav(op, NULL, 0, 0, &r);
	if (ret)
		return ret;
	if ((s32)r.status < 0)
		return -EOPNOTSUPP;
	*version = r.status;
	return 0;
}

static int nav_lookup(struct nav *n, u32 *id)
{
	struct qcom_onenav_result r;
	int ret;

	memset(n->msg, 0, PAGE_SIZE);
	ret = qcom_scm_potter_onenav(QCOM_ONENAV_LOOKUP, n->msg, 0,
				     PAGE_SIZE, &r);
	if (ret)
		return ret;
	if ((u32)r.status == U32_MAX)
		return -ENOENT;
	if (r.status || r.type != QSEE_APP_ID || !r.value || r.value > U32_MAX) {
		pr_err("app lookup result %d, type 0x%llx\n", (int)r.status, r.type);
		return -EIO;
	}
	*id = r.value;
	return 0;
}

static int nav_prepare(struct nav *n)
{
	const struct qcom_tzmem_pool_config cfg = {
		.initial_size = 2 * PAGE_SIZE,
		.policy = QCOM_TZMEM_POLICY_STATIC,
	};
	int ret;

	n->pool = qcom_tzmem_pool_new(&cfg);
	if (IS_ERR(n->pool))
		return PTR_ERR(n->pool);
	n->msg = qcom_tzmem_alloc(n->pool, 2 * PAGE_SIZE, GFP_KERNEL);
	if (!n->msg) {
		ret = -ENOMEM;
		goto free_pool;
	}
	return 0;
free_pool:
	qcom_tzmem_pool_free(n->pool);
	return ret;
}

static void nav_free(struct nav *n)
{
	memzero_explicit(n->msg, 2 * PAGE_SIZE);
	qcom_tzmem_free(n->msg);
	qcom_tzmem_pool_free(n->pool);
}

// Only the original signed 32-bit navigation firmware from the modem
// filesystem. QSEE handles verification and loading, with the bootloader's
// existing cmnlib and application region. Never map that region in Linux.
static int nav_start(struct nav *n)
{
	struct qcom_tzmem_pool_config cfg = {
		.policy = QCOM_TZMEM_POLICY_STATIC
	};
	const struct firmware *fw[8] = { NULL };
	const struct elf32_hdr *eh;
	struct qcom_tzmem_pool *pool;
	struct qcom_onenav_result r;
	char path[48];
	size_t size = 0;
	int ret, i;
	u8 *img, *p;
	u32 id;

	for (i = 0; i < ARRAY_SIZE(fw); ++i) {
		if (!i)
			strscpy(path, POTTER_ONENAV_APP ".mdt", sizeof(path));
		else
			snprintf(path, sizeof(path), POTTER_ONENAV_APP ".b%02d", i - 1);
		ret = request_firmware_direct(&fw[i], path, &n->pdev->dev);
		if (ret)
			goto release;
		if (!fw[i]->size || fw[i]->size > SZ_2M - size) {
			ret = -EINVAL;
			goto release;
		}
		size += fw[i]->size;
	}
	eh = (const struct elf32_hdr *)fw[0]->data;
	if (fw[0]->size < sizeof(*eh) || memcmp(eh->e_ident, ELFMAG, SELFMAG) ||
	    eh->e_ident[EI_CLASS] != ELFCLASS32 ||
	    eh->e_ident[EI_DATA] != ELFDATA2LSB || eh->e_machine != EM_ARM ||
	    eh->e_phnum != ARRAY_SIZE(fw) - 1) {
		ret = -ENOEXEC;
		goto release;
	}
	cfg.initial_size = PAGE_ALIGN(size);
	pool = qcom_tzmem_pool_new(&cfg);
	if (IS_ERR(pool)) {
		ret = PTR_ERR(pool);
		goto release;
	}
	img = qcom_tzmem_alloc(pool, cfg.initial_size, GFP_KERNEL);
	if (!img) {
		ret = -ENOMEM;
		goto destroy;
	}
	p = img;
	for (i = 0; i < ARRAY_SIZE(fw); ++i) {
		memcpy(p, fw[i]->data, fw[i]->size);
		p += fw[i]->size;
	}
	ret = qcom_scm_potter_onenav(QCOM_ONENAV_START, img, fw[0]->size,
				     size, &r);
	if (ret)
		goto free_mem;
	if (r.status || r.type != QSEE_APP_ID || !r.value || r.value > U32_MAX) {
		pr_err("signed app start result %d, type 0x%llx\n", (int)r.status,
		       r.type);
		ret = -EIO;
		goto free_mem;
	}
	n->id = r.value;
	ret = nav_lookup(n, &id);
	if (!ret && id != n->id)
		ret = -EIO;
free_mem:
	qcom_tzmem_free(img);
destroy:
	qcom_tzmem_pool_free(pool);
release:
	for (i = 0; i < ARRAY_SIZE(fw); ++i)
		release_firmware(fw[i]);
	return ret;
}

static int nav_stop(struct nav *n)
{
	struct qcom_onenav_result r;
	int ret;

	if (!n->id)
		return 0;
	ret = qcom_scm_potter_onenav(QCOM_ONENAV_STOP, NULL, n->id, 0, &r);
	if (ret)
		return ret;
	if (r.status) {
		pr_err("navigation app stop result %d\n", (int)r.status);
		return -EIO;
	}
	n->id = 0;
	return 0;
}

// The kernel bridge accepts only this navigation target and these five requests.
#define FPC_NAV 8
enum nav_cmd {
	NAV_INIT = 1,
	NAV_EXIT = 2,
	NAV_POLL = 3,
	NAV_SET_CONFIG = 4,
	NAV_GET_CONFIG = 5
};

struct nav_reply {
	u32 target;
	u32 command;
	s32 status;
	union {
		struct {
			s32 event;
			s32 force;
			s32 down;
			s32 request;
		} poll;
		u32 config[18];
	};
};

static int nav_transfer(struct nav *n, enum nav_cmd cmd)
{
	s32 *response = (s32 *)(n->msg + 64);
	struct nav_reply *nav = (struct nav_reply *)(n->msg + PAGE_SIZE);
	struct qcom_onenav_result r;
	int ret;

	if (!n->id)
		return -ENODEV;
	memset(n->msg, 0, 2 * PAGE_SIZE);
	*response = -EINPROGRESS;
	nav->target = FPC_NAV;
	nav->command = cmd;
	nav->status = -EINPROGRESS;
	if (cmd == NAV_SET_CONFIG)
		memcpy(nav->config, n->config, sizeof(n->config));

	ret = qcom_scm_potter_onenav(QCOM_ONENAV_SEND, n->msg, n->id,
				     2 * PAGE_SIZE, &r);
	if (ret)
		return ret;
	if (r.status || r.type != QSEE_APP_ID || *response || nav->status) {
		pr_err("nav %d result %d, type 0x%llx, transport %d, status %d\n",
		       cmd, (int)r.status, r.type, *response, nav->status);
		return -EIO;
	}
	return 0;
}

static int nav_configure(struct nav *n)
{
	struct nav_reply *reply = (struct nav_reply *)(n->msg + PAGE_SIZE);
	int ret;

	ret = nav_transfer(n, NAV_GET_CONFIG);
	if (ret)
		return ret;
	memcpy(n->config, reply->config, sizeof(n->config));
	// OneNav on potter: 350 ms hold, no double-tap delay, tuned swipe thresholds.
	n->config[1] = 350;
	n->config[2] = 0;
	n->config[4] = n->config[5] = 15;
	n->config[8] = n->config[9] = 16;
	n->config[10] = n->config[11] = 80;
	return nav_transfer(n, NAV_SET_CONFIG);
}

enum { CE_CORE, CE_BUS, CE_IFACE, SPI_CORE, SPI_IFACE };

static int nav_clocks_get(struct nav *n)
{
	static const unsigned int ids[] = {
		[CE_CORE] = GCC_CRYPTO_CLK,
		[CE_BUS] = GCC_CRYPTO_AXI_CLK,
		[CE_IFACE] = GCC_CRYPTO_AHB_CLK,
		[SPI_CORE] = GCC_BLSP2_QUP4_SPI_APPS_CLK,
		[SPI_IFACE] = GCC_BLSP2_AHB_CLK,
	};
	struct of_phandle_args spec = { .args_count = 1 };
	struct clk *clk;
	unsigned int i;
	int ret;

	BUILD_BUG_ON(ARRAY_SIZE(ids) != ARRAY_SIZE(n->clks));
	spec.np = of_find_compatible_node(NULL, NULL, "qcom,gcc-msm8953");
	if (!spec.np)
		return -ENODEV;
	for (i = 0; i < ARRAY_SIZE(ids); i++) {
		spec.args[0] = ids[i];
		clk = of_clk_get_from_provider(&spec);
		if (IS_ERR(clk)) {
			ret = PTR_ERR(clk);
			of_node_put(spec.np);
			goto put;
		}
		n->clks[i].clk = clk;
	}
	of_node_put(spec.np);

	clk = n->clks[SPI_CORE].clk;
	n->old_rate = clk_get_rate(clk);
	ret = clk_set_rate(clk, 4800000);
	if (ret)
		goto put;
	if (clk_get_rate(clk) == 4800000)
		return 0;
	ret = -ERANGE;
	clk_set_rate(clk, n->old_rate);
put:
	while (i)
		clk_put(n->clks[--i].clk);
	return ret;
}

static void nav_clocks_put(struct nav *n)
{
	unsigned int i;

	clk_set_rate(n->clks[SPI_CORE].clk, n->old_rate);
	for (i = 0; i < ARRAY_SIZE(n->clks); i++)
		clk_put(n->clks[i].clk);
}

// Keep secure transactions out of the GPU's runtime power transitions.
// Drop the reference together with the sensor clocks between contacts.
static int nav_wake(struct nav *n)
{
	int ret;

	if (n->clocked)
		return 0;
	ret = pm_runtime_resume_and_get(&n->gpu->dev);
	if (ret < 0)
		return ret;
	ret = clk_bulk_prepare_enable(ARRAY_SIZE(n->clks), n->clks);
	if (ret) {
		pm_runtime_put_autosuspend(&n->gpu->dev);
		return ret;
	}
	n->clocked = true;
	return 0;
}

static void nav_idle(struct nav *n)
{
	if (n->clocked) {
		clk_bulk_disable_unprepare(ARRAY_SIZE(n->clks), n->clks);
		pm_runtime_put_autosuspend(&n->gpu->dev);
		n->clocked = false;
	}
}

// The three Linux GPIOs in msm8953-potter-fps.dtsi. Do not request or
// configure the four reserved SPI pins. Secure firmware owns the bus.
static struct gpiod_lookup_table lines = {
	.dev_id = "potter-onenav",
	.table = { GPIO_LOOKUP("1000000.pinctrl", 48, "irq", GPIO_ACTIVE_HIGH),
		   GPIO_LOOKUP("1000000.pinctrl", 28, "reset", GPIO_ACTIVE_LOW),
		   GPIO_LOOKUP("1000000.pinctrl", 63, "power",
			       GPIO_ACTIVE_HIGH),
		   {} },
};

static irqreturn_t nav_irq(int irq, void *arg)
{
	struct nav *n = arg;

	wake_up(&n->wait);
	return IRQ_HANDLED;
}

static int nav_board(struct nav *n)
{
	struct device *dev = &n->pdev->dev;
	int ret;

	gpiod_add_lookup_table(&lines);
	n->irq_line = gpiod_get(dev, "irq", GPIOD_IN);
	if (IS_ERR(n->irq_line)) {
		ret = PTR_ERR(n->irq_line);
		goto remove;
	}
	n->reset = gpiod_get(dev, "reset", GPIOD_OUT_HIGH);
	if (IS_ERR(n->reset)) {
		ret = PTR_ERR(n->reset);
		goto irq;
	}
	n->power = gpiod_get(dev, "power", GPIOD_OUT_LOW);
	if (IS_ERR(n->power)) {
		ret = PTR_ERR(n->power);
		goto reset;
	}
	if (gpiod_cansleep(n->irq_line)) {
		ret = -EINVAL;
		goto power;
	}
	n->irq = gpiod_to_irq(n->irq_line);
	if (n->irq < 0) {
		ret = n->irq;
		goto power;
	}
	ret = request_irq(n->irq, nav_irq,
			  IRQF_TRIGGER_RISING | IRQF_TRIGGER_FALLING |
				  IRQF_NO_AUTOEN,
			  "potter-onenav", n);
	if (!ret)
		goto remove;
power:
	gpiod_put(n->power);
reset:
	gpiod_put(n->reset);
irq:
	gpiod_put(n->irq_line);
remove:
	gpiod_remove_lookup_table(&lines);
	return ret;
}

static void nav_unboard(struct nav *n)
{
	free_irq(n->irq, n);
	gpiod_put(n->power);
	gpiod_put(n->reset);
	gpiod_put(n->irq_line);
}

static int nav_power_on(struct nav *n)
{
	int ret = gpiod_set_value_cansleep(n->power, 1);

	if (ret)
		return ret;
	usleep_range(5000, 6000);
	ret = gpiod_set_value_cansleep(n->reset, 0);
	if (ret)
		return ret;
	usleep_range(10000, 12000);
	return 0;
}

static int nav_power_off(struct nav *n)
{
	int ret = gpiod_set_value_cansleep(n->reset, 1);
	int off = gpiod_set_value_cansleep(n->power, 0);

	return ret ?: off;
}

enum nav_request { POLL = 0, WAIT_HIGH = 1, WAIT_LOW = 2 };

static bool nav_wanted(struct nav *n)
{
	return !kthread_should_stop() && READ_ONCE(n->opened) &&
	       READ_ONCE(n->owner) && !READ_ONCE(n->suspended);
}

static bool nav_ready(struct nav *n, int level)
{
	int value = gpiod_get_value(n->irq_line);

	return value < 0 || value == level;
}

static void nav_report(struct nav *n, unsigned int key)
{
	input_report_key(n->input, key, 1);
	input_sync(n->input);
	input_report_key(n->input, key, 0);
	input_sync(n->input);
}

static int nav_read(struct nav *n)
{
	struct nav_reply *reply = (struct nav_reply *)(n->msg + PAGE_SIZE);
	unsigned int ready = 0;
	struct contact contact = {};
	int ret;

	while (nav_wanted(n)) {
		int request, level;
		unsigned int key;

		ret = nav_transfer(n, NAV_POLL);
		if (ret)
			return ret;
		request = reply->poll.request;
		if (request < POLL || request > WAIT_LOW)
			return -EPROTO;
		if (!nav_wanted(n))
			return 0;

		key = nav_key(&contact, reply->poll.down, reply->poll.event);
		if (key)
			nav_report(n, key);

		// Poll only while firmware is resolving a contact. Otherwise
		// release all clocks and wait for the requested physical edge.
		if (request == POLL) {
			ready = 0;
			usleep_range(6500, 7500);
			continue;
		}
		level = gpiod_get_value(n->irq_line);
		if (level < 0)
			return level;
		if (level == (request == WAIT_HIGH)) {
			if (++ready > 40)
				return -ETIMEDOUT;
			usleep_range(1500, 2000);
			continue;
		}
		ready = 0;
		nav_idle(n);
		wait_event_idle(n->wait, !nav_wanted(n) ||
						 nav_ready(n, request == WAIT_HIGH));
		ret = nav_wake(n);
		if (ret)
			return ret;
		if (gpiod_get_value(n->irq_line) < 0)
			return -EIO;
	}
	return 0;
}

static int nav_session(struct nav *n)
{
	u32 id;
	int ret = nav_wake(n);

	if (ret)
		return ret;
	// Check ownership before requesting GPIOs or changing reset and power.
	ret = nav_lookup(n, &id);
	if (ret != -ENOENT) {
		nav_idle(n);
		return ret ?: -EBUSY;
	}
	ret = nav_board(n);
	if (ret) {
		nav_idle(n);
		return ret;
	}
	ret = nav_power_on(n);
	if (ret)
		goto power;
	if (!nav_wanted(n))
		goto power;
	ret = nav_start(n);
	if (ret)
		goto stop;
	ret = nav_configure(n);
	if (ret)
		goto stop;
	ret = nav_transfer(n, NAV_INIT);
	if (ret)
		goto stop;
	enable_irq(n->irq);
	WRITE_ONCE(n->active, true);
	ret = nav_read(n);
	WRITE_ONCE(n->active, false);
	disable_irq(n->irq);
	if (nav_wake(n)) {
		pr_err("could not restore clocks for shutdown\n");
		ret = -EIO;
		goto power;
	}
	if (nav_transfer(n, NAV_EXIT))
		ret = -EIO;
stop:
	if (nav_stop(n))
		ret = -EIO;
power:
	if (nav_power_off(n))
		ret = -EIO;
	nav_unboard(n);
	nav_idle(n);
	return ret;
}

// No clock, GPIO or firmware traffic until a navigation client has
// deliberately armed the service and opened the input device.
static int nav_run(struct nav *n)
{
	u32 qsee, sg;
	int ret;

	ret = nav_prepare(n);
	if (ret)
		return ret;
	ret = nav_clocks_get(n);
	if (ret)
		goto free;
	ret = nav_wake(n);
	if (ret)
		goto clocks;
	ret = nav_feature(QCOM_ONENAV_QSEE_VERSION, &qsee);
	if (!ret)
		ret = nav_feature(QCOM_ONENAV_SG_VERSION, &sg);
	if (!ret && (qsee != 0x1001000 || sg != 0x401000))
		ret = -EOPNOTSUPP;
	if (!ret && nav_wanted(n))
		ret = nav_session(n);
	nav_idle(n);
clocks:
	nav_clocks_put(n);
free:
	nav_free(n);
	return ret;
}

// An evdev scan, a keyboard reader or an old shell must never start the
// sensor. Only the unlocked navigation client issues this no-argument ioctl.
// Closing its descriptor, including on a crash, releases the enable request.
static long nav_enable(struct file *file, unsigned int cmd, unsigned long arg)
{
	struct nav *n = &button;

	if (cmd != ONENAV_ENABLE || arg)
		return -ENOTTY;
	if (cmpxchg(&n->owner, NULL, file))
		return -EBUSY;
	wake_up(&n->wait);
	return 0;
}

static int nav_release(struct inode *inode, struct file *file)
{
	struct nav *n = &button;

	if (cmpxchg(&n->owner, file, NULL) == file)
		wake_up(&n->wait);
	return 0;
}

static const struct file_operations nav_fops = {
	.owner = THIS_MODULE,
	.unlocked_ioctl = nav_enable,
	.release = nav_release,
};

static struct miscdevice nav_control = {
	.minor = MISC_DYNAMIC_MINOR,
	.name = "cheip-home-button-enable",
	.nodename = "input/cheip-home-button-enable",
	.fops = &nav_fops,
	.mode = 0400,
};

static int nav_open(struct input_dev *dev)
{
	struct nav *n = input_get_drvdata(dev);

	WRITE_ONCE(n->opened, true);
	wake_up(&n->wait);
	return 0;
}

static void nav_close(struct input_dev *dev)
{
	struct nav *n = input_get_drvdata(dev);

	WRITE_ONCE(n->opened, false);
	wake_up(&n->wait);
}

static int nav_thread(void *arg)
{
	struct nav *n = arg;

	while (!kthread_should_stop()) {
		int ret = 0;

		// Waiting for use or an IRQ must not count toward system load.
		wait_event_idle(n->wait, kthread_should_stop() || nav_wanted(n));
		if (!nav_wanted(n))
			continue;
		mutex_lock(&n->session_lock);
		if (nav_wanted(n))
			ret = nav_run(n);
		mutex_unlock(&n->session_lock);
		if (ret) {
			pr_err("navigation stopped (%d), restoring on-screen controls\n",
			       ret);
			input_unregister_device(n->input);
			n->input = NULL;
			// Keep the task valid until kthread_stop() on module unload.
			wait_event_idle(n->wait, kthread_should_stop());
		}
	}
	return 0;
}

static int nav_pm(struct notifier_block *block, unsigned long action,
		  void *unused)
{
	struct nav *n = container_of(block, struct nav, pm);

	switch (action) {
	case PM_SUSPEND_PREPARE:
	case PM_HIBERNATION_PREPARE:
	case PM_RESTORE_PREPARE:
		WRITE_ONCE(n->suspended, true);
		wake_up(&n->wait);
		// Do not let an in-flight transaction span system suspend.
		mutex_lock(&n->session_lock);
		mutex_unlock(&n->session_lock);
		break;
	case PM_POST_SUSPEND:
	case PM_POST_HIBERNATION:
	case PM_POST_RESTORE:
		WRITE_ONCE(n->suspended, false);
		wake_up(&n->wait);
		break;
	}
	return NOTIFY_OK;
}

static int nav_register(struct nav *n)
{
	struct input_dev *dev = input_allocate_device();
	int ret;

	if (!dev)
		return -ENOMEM;
	n->input = dev;
	input_set_drvdata(dev, n);
	dev->dev.parent = &n->pdev->dev;
	dev->name = "cheip-home-button";
	dev->phys = "potter-onenav/input0";
	dev->id.bustype = BUS_HOST;
	dev->open = nav_open;
	dev->close = nav_close;
	input_set_capability(dev, EV_KEY, ONENAV_TAP);
	input_set_capability(dev, EV_KEY, ONENAV_HOLD);
	input_set_capability(dev, EV_KEY, ONENAV_LEFT);
	input_set_capability(dev, EV_KEY, ONENAV_RIGHT);
	ret = input_register_device(dev);
	if (ret)
		input_free_device(dev);
	return ret;
}

static int __init potter_init(void)
{
	struct nav *n = &button;
	struct device_node *node;
	int ret;

	if (IS_ENABLED(CONFIG_QCOM_QSEECOM) ||
	    !IS_ENABLED(CONFIG_ARM64_4K_PAGES) ||
	    !of_machine_is_compatible("motorola,potter") ||
	    !of_machine_is_compatible("qcom,msm8953") ||
	    !qcom_scm_is_available())
		return -ENODEV;

	node = of_find_compatible_node(NULL, NULL, "qcom,adreno-506.0");
	if (!node)
		return -ENODEV;
	n->gpu = of_find_device_by_node(node);
	of_node_put(node);
	if (!n->gpu)
		return -ENODEV;
	device_lock(&n->gpu->dev);
	ret = device_is_bound(&n->gpu->dev) &&
		      pm_runtime_enabled(&n->gpu->dev) ? 0 : -ENODEV;
	device_unlock(&n->gpu->dev);
	if (ret)
		goto put_gpu;
	init_waitqueue_head(&n->wait);
	mutex_init(&n->session_lock);
	n->pdev = platform_device_register_simple("potter-onenav",
						  PLATFORM_DEVID_NONE, NULL, 0);
	if (IS_ERR(n->pdev)) {
		ret = PTR_ERR(n->pdev);
		goto put_gpu;
	}
	n->pm.notifier_call = nav_pm;
	ret = register_pm_notifier(&n->pm);
	if (ret)
		goto unregister;
	ret = nav_register(n);
	if (ret)
		goto notifier;
	n->worker = kthread_run(nav_thread, n, "potter-nav");
	if (IS_ERR(n->worker)) {
		ret = PTR_ERR(n->worker);
		goto input;
	}
	ret = misc_register(&nav_control);
	if (ret) {
		kthread_stop(n->worker);
		goto input;
	}
	pr_info("OneNav available, waiting for an explicit enable request\n");
	return 0;
input:
	input_unregister_device(n->input);
notifier:
	unregister_pm_notifier(&n->pm);
unregister:
	platform_device_unregister(n->pdev);
put_gpu:
	put_device(&n->gpu->dev);
	return ret;
}

static void __exit potter_exit(void)
{
	struct nav *n = &button;

	misc_deregister(&nav_control);
	unregister_pm_notifier(&n->pm);
	kthread_stop(n->worker);
	if (n->input)
		input_unregister_device(n->input);
	platform_device_unregister(n->pdev);
	put_device(&n->gpu->dev);
}

module_init(potter_init);
module_exit(potter_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Motorola Moto G5 Plus OneNav gesture input");
MODULE_VERSION("potter.3");
