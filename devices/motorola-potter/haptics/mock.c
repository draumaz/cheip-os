// SPDX-License-Identifier: GPL-2.0-only
// Host-only register model. This test never opens a device.
#include <assert.h>
#include <errno.h>
#include <stddef.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
typedef int irqreturn_t;
#define IRQ_HANDLED 1
#define BIT(n) (1U << (n))
#define GENMASK(h,l) ((BIT((h) + 1) - 1) & ~(BIT(l) - 1))
#define FIELD_PREP(mask,v) (((v) << __builtin_ctz(mask)) & (mask))
#define DIV_ROUND_CLOSEST(n,d) (((n) + (d) / 2) / (d))
#define clamp_t(t,n,lo,hi) ((n) < (lo) ? (lo) : (n) > (hi) ? (hi) : (n))
#define READ_ONCE(n) (n)
#define WRITE_ONCE(n,v) ((n) = (v))
#define container_of(p,t,n) ((t *)((char *)(p) - offsetof(t, n)))
#define atomic_read(p) (*(p))
#define atomic_set(p,v) (*(p) = (v))
#define mutex_lock(p) do { assert(!*(p)); *(p) = 1; } while (0)
#define mutex_unlock(p) do { assert(*(p)); *(p) = 0; } while (0)
#define dev_dbg(...) ((void)0)
#define dev_crit(...) ((void)0)
enum hap_play_control { HAP_STOP, HAP_PAUSE, HAP_PLAY };
struct work_struct { bool queued; };
struct spmi_haptics {
	int magnitude, play_lock;
	u32 base, vmax;
	struct work_struct work;
};
struct input_dev { struct spmi_haptics *h; };
struct ff_effect { struct { struct { u16 strong_magnitude, weak_magnitude; } rumble; } u; };
#define input_get_drvdata(p) ((p)->h)
#define schedule_work(p) ((p)->queued = true)
#define cancel_work_sync(p) ((p)->queued = false)

static bool faulted;
static u8 regs[256];
static int fail_at, attempts, starts, clears;
static struct spmi_haptics motor = {.base = 0xc000, .vmax = 1740};
static struct input_dev input = {&motor};

static int transaction(struct spmi_haptics *h)
{
	assert(h->play_lock);
	return ++attempts == fail_at ? -EIO : 0;
}

static int spmi_haptics_read(struct spmi_haptics *h, u32 addr, u8 *v, int n)
{
	assert(n == 1 && addr == 0xc00a);
	if (transaction(h))
		return -EIO;
	*v = regs[addr - h->base];
	return 0;
}

static int spmi_haptics_write(struct spmi_haptics *h, u32 addr, u8 *v, int n)
{
	assert(n == 1 && (addr == 0xc046 || addr == 0xc070 || addr == 0xc059));
	if (transaction(h))
		return -EIO;
	if (addr == 0xc059) {
		assert(faulted && !regs[0x46] && !regs[0x70] && *v == 1);
		clears++;
	} else if (addr == 0xc070 && *v) {
		assert(!faulted && regs[0x46] == 0x80 && *v == 0x80);
		starts++;
	}
	regs[addr - h->base] = *v;
	return 0;
}

static int spmi_haptics_write_masked(struct spmi_haptics *h, u32 addr, u8 mask, u8 v)
{
	assert(addr == 0xc051 && mask == 0x7e);
	if (transaction(h))
		return -EIO;
	regs[0x51] = (regs[0x51] & ~mask) | (v & mask);
	return 0;
}

static int spmi_haptics_set_auto_res(struct spmi_haptics *h, bool enable)
{
	assert(!enable);
	return transaction(h);
}

#include "driver-under-test.inc"

static int queue(u16 strong, u16 weak)
{
	struct ff_effect e = {.u.rumble = {strong, weak}};
	return spmi_haptics_play_effect(&input, NULL, &e);
}

static void dispatch(void)
{
	assert(motor.work.queued);
	motor.work.queued = false;
	spmi_haptics_work(&motor.work);
	assert(!motor.play_lock);
}

static void assert_latched(void)
{
	int previous = starts;
	assert(faulted);
	assert(queue(65535, 65535) == -EIO);
	spmi_haptics_work(&motor.work);
	spmi_haptics_close(&input);
	assert(faulted && starts == previous && !regs[0x46] && !regs[0x70]);
}

int main(void)
{
	assert(HAP_SC_DEB_8_CYCLES == 1 && HAP_VMAX_MAX_MV == 1740);
	assert(HAP_ILIM_400_MA == 0 && HAP_VMAX_MIN_MV == 116);
	for (int weak = 0; weak < 2; weak++) {
		int last = 0;
		for (int i = 0; i <= UINT16_MAX; i++) {
			regs[0x51] = 0x7e; // Simulate a stale high setting with overdrive.
			assert(queue(weak ? 0 : i, weak ? i : 0) == 0);
			dispatch();
			if (i < (weak ? 4 : 1)) {
				assert(!regs[0x46] && !regs[0x70]);
				continue;
			}
			assert(!faulted && regs[0x46] && regs[0x70]);
			int mv = (regs[0x51] >> 1) * 116;
			assert(mv >= 116 && mv <= 1740 && mv >= last);
			last = mv;
		}
		// Full weak input requests 522 mV, halfway between two levels.
		assert(last == (weak ? 580 : 1740));
	}
	assert(queue(65535, 0) == 0);
	spmi_haptics_close(&input);
	assert(!motor.work.queued && !regs[0x46] && !regs[0x70]);
	puts("OK: all 131072 strong and weak inputs, voltage limits, close");

	for (int failure = 0; failure <= 2; failure++) {
		faulted = false; // Fresh mock instance for each fault.
		assert(queue(65535, 0) == 0);
		dispatch();
		assert(queue(65535, 0) == 0); // Work pending when the IRQ arrives.
		clears = attempts = 0;
		fail_at = failure;
		assert(spmi_haptics_sc_irq_handler(1, &motor) == IRQ_HANDLED);
		assert(attempts >= 2 && clears == (failure == 0));
		assert(!regs[0x46] || !regs[0x70]);
		assert_latched();
	}
	for (int failure = 0; failure <= 5; failure++) {
		faulted = false;
		regs[0x0a] = failure ? 0 : SC_FLAG_BIT;
		attempts = 0;
		fail_at = failure;
		assert(queue(65535, 0) == 0);
		dispatch();
		assert(!regs[0x46] && !regs[0x70]);
		assert_latched();
	}
	puts("OK: interrupt, pending work, two stop failures, status flag, five I/O failures");
}
