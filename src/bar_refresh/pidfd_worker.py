"""Private protocol for restarting the five verified regular Polybar bars."""

import os
import select
import signal
import sys
from contextlib import ExitStack


BARS = (
    (b"log", b"current.ini"),
    (b"secondary", b"current.ini"),
    (b"top", b"current.ini"),
    (b"primary", b"current.ini"),
    (b"primary", b"workspace.ini"),
)


class Failure(Exception):
    pass


def require(condition, error="IDENTITY"):
    if not condition:
        raise Failure(error)


def snapshot(directory, name, limit):
    fd = os.open(name, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW, dir_fd=directory)
    with os.fdopen(fd, "rb") as file:
        content = file.read(limit + 1)
    require(len(content) <= limit)
    return content


def status_ready(content, uid, pid):
    needed = {b"Pid", b"Tgid", b"Uid", b"SigCgt", b"SigBlk", b"SigPnd", b"ShdPnd"}
    status = {}
    for row in content.splitlines():
        field, sep, value = row.partition(b":")
        if sep and field in needed:
            require(field not in status)
            status[field] = value.split()
    require(status.keys() == needed)
    pid = str(pid).encode()
    require(status[b"Pid"] == [pid] and status[b"Tgid"] == [pid])
    require(status[b"Uid"] == [str(uid).encode()] * 4)
    bit = 1 << (signal.SIGUSR1 - 1)
    for name in (b"SigCgt", b"SigBlk", b"SigPnd", b"ShdPnd"):
        require(len(status[name]) == 1 and len(status[name][0]) == 16, "HANDLER")
    require(int(status[b"SigCgt"][0], 16) & bit, "HANDLER")
    require(not any(int(status[name][0], 16) & bit for name in (b"SigBlk", b"SigPnd", b"ShdPnd")), "HANDLER")


def start_time(stat, pid):
    require(stat.startswith(str(pid).encode() + b" ("))
    return int(stat.rsplit(b") ", 1)[1].split()[19])


def regular_argv(content, slot, home):
    name, config = BARS[slot]
    argv = content.split(b"\0")
    require(len(argv) == 5 and argv[1:] == [name, b"-c", os.path.join(home, b".config/polybar", config), b""])
    require(argv[0] == b"polybar" or (argv[0].startswith(b"/") and argv[0].endswith(b"/polybar")))


def verify(target, slot, home, executable, uid):
    pid, start, fd, directory = target
    ready = select.poll()
    ready.register(fd, select.POLLIN)
    require(not ready.poll(0))
    require(os.fstat(directory).st_uid == uid)
    exe = os.stat("exe", dir_fd=directory)
    binary = os.stat("/usr/bin/polybar")
    require((exe.st_dev, exe.st_ino) == executable == (binary.st_dev, binary.st_ino))
    require(snapshot(directory, "comm", 64) == b"polybar\n")
    require(start_time(snapshot(directory, "stat", 4096), pid) == start)
    regular_argv(snapshot(directory, "cmdline", 8192), slot, home)
    status_ready(snapshot(directory, "status", 16384), uid, pid)
    require(not ready.poll(0))


def run(argv):
    require(hasattr(os, "pidfd_open") and hasattr(signal, "pidfd_send_signal"), "UNAVAILABLE")
    uid = os.getuid()
    require(uid != 0 and uid == os.geteuid())
    require(len(argv) == 14 and argv[0] in ("check", "refresh"))
    mode, home, device, inode, *pairs = argv
    home = os.fsencode(home)
    require(os.path.isabs(home))
    executable = (int(device), int(inode))
    targets = []
    with ExitStack() as opened:
        for slot, (pid_text, start_text) in enumerate(zip(pairs[::2], pairs[1::2])):
            pid, start = int(pid_text), int(start_text)
            require(1 < pid <= 0x7FFFFFFF and start > 0 and all(pid != t[0] for t in targets))
            try:
                fd = os.pidfd_open(pid)
            except OSError as error:
                raise Failure("UNAVAILABLE") from error
            opened.callback(os.close, fd)
            directory = os.open(f"/proc/{pid}", os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC | os.O_NOFOLLOW)
            opened.callback(os.close, directory)
            target = (pid, start, fd, directory)
            verify(target, slot, home, executable, uid)
            targets.append(target)
        if mode == "refresh":
            for _, _, fd, _ in targets:
                try:
                    signal.pidfd_send_signal(fd, 0)  # Check authorization without delivering a signal.
                except OSError as error:
                    raise Failure("REFUSED") from error
        print("READY")
        if mode == "check":
            return
        for slot, target in enumerate(targets):
            choice = sys.stdin.buffer.readline(16)
            if not choice:
                return
            require(choice == f"GO {slot}\n".encode())
            verify(target, slot, home, executable, uid)
            try:
                signal.pidfd_send_signal(target[2], signal.SIGUSR1)
            except OSError as error:
                raise Failure("REFUSED") from error
            print("SENT")


if __name__ == "__main__":
    try:
        run(sys.argv[1:])
    except Failure as error:
        print(*error.args)
        sys.exit(1)
    except (OSError, ValueError, IndexError):
        print("IDENTITY")
        sys.exit(1)
