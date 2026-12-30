# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs a person's scripts beside Orrastra. One JSON line each way for every message (src/python.rs is the other end)."""

import _thread
import json
import os
import queue
import signal
import sys
import threading
import traceback

_answers, _scripts = queue.SimpleQueue(), queue.SimpleQueue()
_lock, _asking = threading.Lock(), threading.Lock()

# The two pipes get numbers of their own, because every program and C library writes to the usual ones.
_from = os.fdopen(os.dup(0), encoding="utf-8")
_pipe = os.fdopen(os.dup(1), "w", encoding="utf-8", errors="replace", newline="\n")
_others, _in = os.pipe()
os.dup2(os.open(os.devnull, os.O_RDONLY), 0)
os.dup2(_in, 1)
os.dup2(_in, 2)


def _send(**what):
    line = json.dumps(what, ensure_ascii=False, allow_nan=False) + "\n"
    with _lock:
        _pipe.write(line)
        _pipe.flush()


class _Print:
    encoding = "utf-8"

    def __init__(self):
        self.rest = ""

    def write(self, text):
        self.rest += text
        if "\n" in self.rest:
            whole, self.rest = self.rest.rsplit("\n", 1)
            _send(print=whole)
        return len(text)

    def flush(self):
        if self.rest:
            _send(print=self.rest)
            self.rest = ""

    def isatty(self):
        return False


class App:
    """The open scene. Every tool of Orrastra is a method: app.add_cube(), app.move(objects="Cube", by=[0, 0, 1])."""

    def __getattr__(self, command):
        if command.startswith("_"):
            raise AttributeError(command)
        return lambda **inputs: self.run(command, **inputs)

    def run(self, command, **inputs):
        """Runs a tool by its name. Gives the answer of a question, or the id of what the tool made or picked."""
        with _asking:  # a script can have threads
            _send(call=command, args=inputs)
            said = _answers.get()
        if "error" in said:
            raise RuntimeError(said["error"])
        return said["ok"]


def _print_others():
    for line in os.fdopen(_others, encoding="utf-8", errors="replace"):
        _send(print=line.rstrip("\n"))


def _listen():
    for line in _from:
        said = json.loads(line)
        if "run" in said:
            _scripts.put(said["run"])
        elif "stop" in said:
            _thread.interrupt_main()
        else:
            _answers.put(said)
    # Orrastra is gone, and so is everything a script started. On Windows that happens by itself (family.rs).
    if hasattr(os, "killpg"):
        os.killpg(0, signal.SIGKILL)
    os._exit(1)


def _main():
    sys.stdout = sys.stderr = _Print()
    threading.Thread(target=_listen, daemon=True).start()
    threading.Thread(target=_print_others, daemon=True).start()
    app = App()
    while True:
        code, failed = _scripts.get(), None
        try:
            exec(compile(code, "script", "exec"), {"__name__": "__main__", "app": app})
        except KeyboardInterrupt:
            failed = "Stopped"
        except SystemExit:
            pass
        except BaseException as e:
            trace = e.__traceback__.tb_next if e.__traceback__ else None  # from the script's own first line on
            failed = "".join(traceback.format_exception(type(e), e, trace)).rstrip()
        sys.stdout.flush()
        _send(done=failed)


_main()
