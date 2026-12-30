# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs a person's scripts beside Orrastra. One JSON line each way for every message (src/python.rs is the other end)."""

import _thread
import json
import queue
import sys
import threading
import traceback

_pipe, _answers, _scripts = sys.stdout, queue.SimpleQueue(), queue.SimpleQueue()
_lock = threading.Lock()


def _send(**what):
    with _lock:
        _pipe.write(json.dumps(what) + "\n")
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
    """The open scene. Every tool of Orrastra is a method: app.add_cube(), app.move(nodes="a", by=[0, 0, 1])."""

    def __getattr__(self, command):
        if command.startswith("_"):
            raise AttributeError(command)
        return lambda **inputs: self.run(command, **inputs)

    def run(self, command, **inputs):
        """Runs a tool by its name. Gives the answer of a question, or the name of what the tool picked."""
        _send(call=command, args=inputs)
        said = _answers.get()
        if "error" in said:
            raise RuntimeError(said["error"])
        return said["ok"]


def _listen():
    for line in sys.stdin:
        said = json.loads(line)
        if "run" in said:
            _scripts.put(said["run"])
        elif "stop" in said:
            _thread.interrupt_main()
        else:
            _answers.put(said)
    _thread.interrupt_main()  # Orrastra is gone
    _scripts.put(None)


def _main():
    sys.stdout = sys.stderr = _Print()
    threading.Thread(target=_listen, daemon=True).start()
    app = App()
    while (code := _scripts.get()) is not None:
        failed = None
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
