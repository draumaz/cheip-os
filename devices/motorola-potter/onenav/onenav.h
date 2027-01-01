/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef POTTER_ONENAV_H
#define POTTER_ONENAV_H

// Motorola's uinput-fpc key layout. There are no raw contact keys.
enum {
	ONENAV_TAP = 616,
	ONENAV_HOLD = 617,
	ONENAV_RIGHT = 620,
	ONENAV_LEFT = 621,
};

enum nav_event {
	EVENT_NONE = 0,
	EVENT_TAP = 1,
	EVENT_HOLD = 2,
	EVENT_LEFT = 3,
	EVENT_RIGHT = 4,
	EVENT_UP = 5,
	EVENT_DOWN = 6,
};

struct contact {
	bool down;
	bool acted;
};

// A hold or swipe can be recognized while the finger is still down.
// Suppress subsequent classifications, including a tap on release.
static inline unsigned int nav_key(struct contact *c, bool down, int event)
{
	if (down && !c->down)
		c->acted = false;
	c->down = down;
	if (event == EVENT_NONE) {
		if (!down)
			c->acted = false;
		return 0;
	}
	if (c->acted)
		return 0;
	c->acted = true;
	switch (event) {
	case EVENT_TAP:
		return ONENAV_TAP;
	case EVENT_HOLD:
		return ONENAV_HOLD;
	case EVENT_LEFT:
		return ONENAV_LEFT;
	case EVENT_RIGHT:
		return ONENAV_RIGHT;
	default:
		return 0;
	}
}
#endif
