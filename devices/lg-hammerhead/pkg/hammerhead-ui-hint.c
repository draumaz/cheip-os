// SPDX-License-Identifier: GPL-2.0-or-later
// Run as a child of cheip-session, which execs cheip-shell in place.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/sched.h>
#include <linux/sched/types.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/inotify.h>
#include <sys/syscall.h>
#include <unistd.h>

/* 896/1024 requests about 2 GHz on Krait, subject to thermal limits.
 * Leave enough time between frames for the launcher to settle.
 */
#define UI_MIN 896
#define QUIET_MS 120

static volatile sig_atomic_t stop;

static void terminate(int sig)
{
	(void)sig;
	stop = 1;
}

static int hint(pid_t ui, unsigned int min)
{
	/* KEEP_POLICY would also keep reset-on-fork clear on this kernel. */
	struct sched_attr a = {
		.size = sizeof(a),
		.sched_policy = SCHED_NORMAL,
		.sched_flags = SCHED_FLAG_KEEP_PARAMS | SCHED_FLAG_RESET_ON_FORK |
			       SCHED_FLAG_UTIL_CLAMP_MIN,
		.sched_util_min = min,
	};

	return syscall(SYS_sched_setattr, ui, &a, 0);
}

int main(int argc, char **argv)
{
	struct pollfd fds[2] = { { .events = POLLIN }, { .events = POLLIN } };
	struct sigaction sa = { .sa_handler = terminate };
	struct sched_attr attr = { 0 };
	pid_t ui = getppid();
	int touch = -1;
	bool active = false;

	if ((argc != 3 && argc != 4) || ui <= 1 || strtol(argv[1], NULL, 10) != ui)
		return 1;
	fds[0].fd = syscall(SYS_pidfd_open, ui, 0);
	fds[1].fd = inotify_init1(IN_CLOEXEC | IN_NONBLOCK);
	if (fds[0].fd < 0 || fds[1].fd < 0 ||
	    inotify_add_watch(fds[1].fd, argv[2], IN_ACCESS) < 0 ||
	    syscall(SYS_sched_getattr, ui, &attr, sizeof(attr), 0) < 0 ||
	    attr.sched_policy != SCHED_NORMAL || attr.sched_util_min ||
	    attr.sched_util_max < UI_MIN || getppid() != ui)
		return 1;

	/* Wake on the first touch read as well as on DRM events. A
	 * missing touchscreen symlink only delays the first boost.
	 */
	if (argc == 4)
		touch = inotify_add_watch(fds[1].fd, argv[3], IN_ACCESS);

	sigemptyset(&sa.sa_mask);
	if (sigaction(SIGTERM, &sa, NULL) || sigaction(SIGINT, &sa, NULL))
		return 1;

	/* These are just file access notifications. Never open either
	 * device or consume input events. Block between animations.
	 */
	while (!stop) {
		struct inotify_event ev;
		int n = poll(fds, 2, active ? QUIET_MS : -1);

		if (n < 0 && errno == EINTR)
			continue;
		if (n < 0 || fds[0].revents || getppid() != ui)
			break;
		if (n) {
			if (read(fds[1].fd, &ev, sizeof(ev)) != sizeof(ev))
				break;
			if ((ev.mask & IN_IGNORED) && ev.wd == touch)
				continue;
			if (!(ev.mask & IN_ACCESS))
				break;
			if (!active && hint(ui, UI_MIN))
				return 1;
			active = true;
		} else {
			/* Reset the minimum to the scheduling class default. */
			if (hint(ui, UINT32_MAX))
				break;
			active = false;
		}
	}
	if (active && getppid() == ui)
		hint(ui, UINT32_MAX);
	return 0;
}
