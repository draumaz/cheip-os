// SPDX-License-Identifier: GPL-2.0-only
// Host test only. No Linux headers, sensor, firmware files or SMC calls.
#include <assert.h>
#include <errno.h>
#include <stdbool.h>
#include <stdint.h>
#include <sys/ioctl.h>
#include <stdio.h>
#include <string.h>

typedef uint32_t u32;
typedef int32_t s32;
#include "onenav.h"
#include "events.h"

enum failure {
	NONE,
	WAKE,
	CLOCK,
	BOARD,
	ALREADY_OWNED,
	POWER_ON,
	START,
	GET,
	SET,
	INIT,
	READ,
	EXIT,
	STOP,
	POWER_OFF,
	INVALID_REQUEST,
	STUCK_LINE,
	GPIO_ERROR
};

#define PAGE_SIZE 4096
#define WRITE_ONCE(x, v) ((x) = (v))
#define pr_err(...) ((void)0)
#define usleep_range(...) ((void)0)
#define enable_irq(x) ((x) = true)
#define disable_irq(x) ((x) = false)
#define gpiod_get_value(x) (x)
#define wait_event_idle(queue, condition)            \
	do {                                         \
		assert(!(condition) && !n->clocked); \
		if (n->close_waiting)                \
			n->opened = false;           \
		else                                 \
			n->irq_line ^= 1;            \
		++(queue);                           \
		assert(condition);                   \
	} while (0)

struct file { int i; };
struct inode;
struct platform_device { int dev; };
static struct platform_device gpu;
static struct file client;

struct nav {
	_Alignas(8) unsigned char msg[2 * PAGE_SIZE];
	u32 config[18];
	bool active, clocked, irq, powered, loaded, opened, close_waiting;
	bool suspended, board;
	struct file *owner;
	struct platform_device *gpu;
	int runtime_refs;
	int wait, irq_line, reads, fault;
	unsigned int keys[8], sent;
};

static struct nav button;

static struct file *exchange(struct file **slot, struct file *old,
			     struct file *next)
{
	struct file *current = *slot;

	if (old == current)
		*slot = next;
	return current;
}

#define cmpxchg exchange
#define READ_ONCE(x) (x)
#define kthread_should_stop() false
#define wake_up(queue) (++*(queue))
#define pm_runtime_resume_and_get(device) \
	(assert((device) == &gpu.dev), n->fault == WAKE ? -EIO : ++n->runtime_refs)
#define pm_runtime_put_autosuspend(device) \
	assert((device) == &gpu.dev && --n->runtime_refs == 0)
#define clk_bulk_prepare_enable(...) (n->fault == CLOCK ? -EIO : 0)
#define clk_bulk_disable_unprepare(...) assert(n->runtime_refs == 1)
#include "gate.h"

static int nav_board(struct nav *n)
{
	assert(!n->board && n->runtime_refs == 1);
	if (n->fault == BOARD)
		return -EIO;
	n->board = true;
	return 0;
}

static void nav_unboard(struct nav *n)
{
	assert(n->board && !n->powered);
	n->board = false;
}

static int nav_lookup(struct nav *n, u32 *id)
{
	assert(n->clocked && !n->powered);
	*id = 1;
	return n->fault == ALREADY_OWNED ? 0 : -ENOENT;
}

static int nav_power_on(struct nav *n)
{
	assert(n->board && n->fault != ALREADY_OWNED);
	n->powered = true;
	return n->fault == POWER_ON ? -EIO : 0;
}

static int nav_power_off(struct nav *n)
{
	assert(!n->irq && !n->active);
	n->powered = false;
	return n->fault == POWER_OFF ? -EIO : 0;
}

static int nav_start(struct nav *n)
{
	assert(n->clocked && n->powered);
	n->loaded = true;
	return n->fault == START ? -EIO : 0;
}

static int nav_stop(struct nav *n)
{
	assert(n->powered && n->clocked);
	n->loaded = false;
	return n->fault == STOP ? -EIO : 0;
}

static void nav_report(struct nav *n, unsigned int key)
{
	assert(n->sent < 8 && nav_wanted(n) && n->irq);
	n->keys[n->sent++] = key;
}

static int nav_transfer(struct nav *n, enum nav_cmd cmd)
{
	struct nav_reply *r = (void *)(n->msg + PAGE_SIZE);

	assert(n->powered && n->clocked && n->loaded && n->runtime_refs == 1);
	memset(r, 0, sizeof(*r));
	switch (cmd) {
	case NAV_GET_CONFIG:
		r->config[0] = 10;
		r->config[17] = 121;
		return n->fault == GET ? -EIO : 0;
	case NAV_SET_CONFIG:
		assert(n->config[0] == 10 && n->config[1] == 350);
		assert(n->config[2] == 0 && n->config[17] == 121);
		assert(n->config[4] == 15 && n->config[5] == 15);
		assert(n->config[8] == 16 && n->config[9] == 16);
		assert(n->config[10] == 80 && n->config[11] == 80);
		return n->fault == SET ? -EIO : 0;
	case NAV_INIT:
		return n->fault == INIT ? -EIO : 0;
	case NAV_EXIT:
		assert(!n->irq && !n->active);
		return n->fault == EXIT ? -EIO : 0;
	case NAV_POLL:
		assert(n->irq && n->active && n->reads < 80);
		n->reads++;
		if (n->fault == READ)
			return -EIO;
		if (n->fault == INVALID_REQUEST) {
			r->poll.request = 9;
			return 0;
		}
		if (n->fault == STUCK_LINE || n->fault == GPIO_ERROR) {
			n->irq_line = n->fault == STUCK_LINE ? 1 : -EIO;
			r->poll.request = WAIT_HIGH;
			return 0;
		}
		switch (n->reads) {
		case 1:
			r->poll.request = WAIT_HIGH;
			break;
		case 2:
			r->poll.down = 1;
			break;
		case 3:
			r->poll.event = EVENT_HOLD;
			r->poll.down = 1;
			break;
		case 4:
			r->poll.event = EVENT_HOLD;
			r->poll.down = 1;
			break;
		case 5:
			r->poll.event = EVENT_TAP;
			r->poll.request = WAIT_LOW;
			break;
		case 6:
			r->poll.down = 1;
			break;
		case 7:
			r->poll.event = EVENT_TAP;
			break;
		default:
			n->opened = false;
			break;
		}
		return 0;
	}
	return -EINVAL;
}

#include "session.h"

static void check_enable(void)
{
	struct file other = {};

	button.opened = true;
	assert(!nav_wanted(&button));
	assert(nav_enable(&client, 0, 0) == -ENOTTY);
	assert(nav_enable(&client, ONENAV_ENABLE, 1) == -ENOTTY);
	assert(!nav_wanted(&button));
	assert(!nav_enable(&client, ONENAV_ENABLE, 0));
	assert(nav_wanted(&button));
	assert(nav_enable(&other, ONENAV_ENABLE, 0) == -EBUSY);
	assert(!nav_release(NULL, &other));
	assert(nav_wanted(&button));
	button.suspended = true;
	assert(!nav_wanted(&button));
	button.suspended = false;
	button.opened = false;
	assert(!nav_wanted(&button));
	button.opened = true;
	assert(!nav_release(NULL, &client));
	assert(!nav_wanted(&button));
}

static void check_contacts(void)
{
	const unsigned int expected[] = { 0, 616, 617, 621, 620, 0, 0, 0 };

	for (int event = 0; event <= 7; event++) {
		struct contact c = {};

		assert(nav_key(&c, true, EVENT_NONE) == 0);
		assert(nav_key(&c, true, event) == expected[event]);
		assert(nav_key(&c, true, event) == 0);
		assert(nav_key(&c, false, event) == 0);
	}

	// A hold or swipe followed by a different classification at lift
	// must still navigate once. Vertical contacts stay inert.
	for (int first = EVENT_HOLD; first <= EVENT_DOWN; first++) {
		for (int last = EVENT_TAP; last <= EVENT_DOWN; last++) {
			struct contact c = {};

			assert(!nav_key(&c, true, EVENT_NONE));
			assert(nav_key(&c, true, first) == expected[first]);
			assert(!nav_key(&c, true, EVENT_NONE));
			assert(!nav_key(&c, false, last));
			// The next real contact works without an idle poll.
			assert(!nav_key(&c, true, EVENT_NONE));
			assert(nav_key(&c, false, EVENT_TAP) == ONENAV_TAP);
			assert(!nav_key(&c, false, EVENT_TAP));
		}
	}
}

int main(void)
{
	check_enable();
	check_contacts();
	for (int fault = NONE; fault <= GPIO_ERROR; fault++) {
		struct nav n = {
			.fault = fault,
			.opened = true,
			.owner = &client,
			.gpu = &gpu,
		};
		int ret = nav_session(&n);

		assert((ret == 0) == (fault == NONE));
		assert(!n.clocked && !n.active && !n.powered && !n.irq &&
		       !n.loaded && !n.board && !n.runtime_refs);
		if (fault == GPIO_ERROR)
			assert(n.reads == 1 && !n.sent);
		if (fault == NONE) {
			assert(n.wait == 2 && n.sent == 2);
			assert(n.keys[0] == 617 && n.keys[1] == 616);
		}
	}

	// Lock or change modes while the phone is waiting for a touch.
	struct nav close = {
		.opened = true,
		.owner = &client,
		.gpu = &gpu,
		.close_waiting = true,
	};

	assert(!nav_session(&close));
	assert(close.wait == 1 && close.reads == 1 && !close.sent);
	assert(!close.clocked && !close.active && !close.powered &&
	       !close.irq && !close.loaded);
	// Reopen the same device and process a fresh contact.
	close.close_waiting = false;
	close.opened = true;
	close.reads = 0;
	assert(!nav_session(&close));
	assert(close.sent == 2 && close.keys[0] == ONENAV_HOLD &&
	       close.keys[1] == ONENAV_TAP);
	puts("OneNav: mapping, one action per contact, idle IRQ waits, reopen, explicit enable, PM and fault cleanup passed");
	return 0;
}
