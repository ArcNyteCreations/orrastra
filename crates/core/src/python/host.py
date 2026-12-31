# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs scripts, or one add-on, beside Orrastra. One JSON line each way for every message (host.rs is the other end)."""

import _thread
import ast
import builtins
import codecs
import io
import itertools
import json
import linecache
import math
import mmap
import os
import queue
import signal
import struct
import sys
import threading
import time
import traceback

LONGEST = 10_000  # letters of a printed line that are kept
_how = json.loads(sys.argv[1])
_answers, _runs = queue.SimpleQueue(), queue.SimpleQueue()
_lock, _asking, _saying = threading.Lock(), threading.Lock(), threading.RLock()

# The two pipes get numbers of their own, because every program and C library writes to the usual ones.
_from = os.fdopen(os.dup(0), encoding="utf-8")
_pipe = os.fdopen(os.dup(1), "w", encoding="utf-8", errors="replace", newline="\n")
_others, _in = os.pipe()
os.dup2(os.open(os.devnull, os.O_RDONLY), 0)
os.dup2(_in, 1)
os.dup2(_in, 2)
if _how["memory"] and os.name == "posix":  # on Windows the job it runs in has the limit (family.rs)
    import resource

    resource.setrlimit(resource.RLIMIT_DATA, (_how["memory"], _how["memory"]))


class Error(RuntimeError):
    """Orrastra could not do what a script asked for."""


def _plain(value):
    if hasattr(value, "tolist"):  # an array of numpy, or a memoryview
        return value.tolist()
    raise TypeError(f"Orrastra takes numbers, text, lists and dicts, no {type(value).__name__}")


def _send(**what):
    try:
        line = json.dumps(what, ensure_ascii=False, allow_nan=False, default=_plain) + "\n"
    except ValueError as e:
        raise Error("Infinity and nan are no numbers Orrastra can take") from e
    with _lock:
        _pipe.write(line)
        _pipe.flush()


# What is printed waits here for a moment, so that a million short lines are not a million messages.
_said, _long = [], 0


def _say(name, text):
    global _long
    with _saying:
        _said.append((name, text))
        _long += len(text)
        if _long > 50_000:
            _say_now()


def _short(line):
    more = len(line) - LONGEST
    return line if more <= 0 else f"{line[:LONGEST]} ... and {more:,} more letters"


def _say_now():
    global _long
    with _saying:
        said, _long = _said[:], 0
        _said.clear()
        for name, part in itertools.groupby(said, lambda s: s[0]):
            text = "".join(text for _, text in part)
            _send(**{name: "\n".join(map(_short, text.split("\n")))})


class _Print:
    encoding, errors, closed = "utf-8", "replace", False

    def __init__(self, name):
        self.name = name

    def write(self, text):
        if not isinstance(text, str):
            raise TypeError(f"write() takes text, no {type(text).__name__}")
        _say(self.name, text)
        return len(text)

    def writelines(self, lines):
        for line in lines:
            self.write(line)

    def flush(self):
        _say_now()

    def isatty(self):
        return False

    def writable(self):
        return True


class App:
    """The open scene. Every tool of Orrastra is a method: app.add_cube(), app.move(objects="Cube", by=[0, 0, 1])."""

    def __init__(self):
        self._over = False
        self._told = 0.0
        self.settings = {}  # of the add-on

    def __getattr__(self, command):
        if command.startswith("_"):
            raise AttributeError(command)

        def call(*given, **inputs):
            if given:
                raise Error(f"Write the inputs with their names. app.help({command!r}) lists them")
            return self.run(command, **inputs)

        call.__name__ = command
        return call

    def run(self, command, /, **inputs):
        """Runs a tool by its name. Gives the answer of a question, or the id of what the tool made or picked: a list of
        them when it was more than one."""
        with _asking:  # a script can have threads
            if self._over:
                raise Error("This script is over. A thread of it can't go on with the scene")
            _say_now()
            _send(call=command, args=inputs)
            said = _answers.get()
            if "error" in said:
                raise Error(said["error"])
            ok = said["ok"]
            if isinstance(ok, dict) and "shared" in ok and "shape" in ok:
                return _data(ok["shared"], ok["of"], ok["shape"])  # before the next call: it is only there until then
            return ok

    def help(self, command=""):
        """Prints what a tool does and takes."""
        print(self.run("help", command=command))

    def progress(self, done, total=0, text=""):
        """Shows how far the script is, beside its Stop button."""
        now = time.monotonic()
        if now - self._told > 0.03 or done == total:
            self._told = now
            _send(progress=[float(done), float(total)], text=str(text)[:200])

    def set_data(self, name, value, object=None):
        """Keeps something of this add-on in the scene, or with an object. It stays there when the add-on is gone."""
        self.run("set_custom", name=name, value=value, object=object, owner=_addon_id())

    def data(self, name, default=None, object=None):
        """What was kept with set_data."""
        said = self.run("get_custom", object=object, owner=_addon_id())
        return said.get(name, default)


def _addon_id():
    if not _how["addon"]:
        raise Error("set_data and data are for add-ons. A script keeps things in the scene with app.set_custom")
    return _how["addon"]["id"]


def _data(name, of, shape):
    """Numbers in memory that Orrastra shares. Nothing is copied: numpy.asarray takes it as it is."""
    if not all(shape):
        return memoryview(b"").cast(of)
    _ours.on = True
    try:
        if os.name == "nt":
            shared = mmap.mmap(-1, math.prod(shape) * struct.calcsize(of), tagname=name, access=mmap.ACCESS_READ)
        else:
            with open(name, "rb") as file:
                shared = mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ)
    finally:
        _ours.on = False
    return memoryview(shared).cast(of, shape)


# What an add-on said it uses is all it gets. This tells an honest add-on what it forgot; it is no wall against a bad one.
_ours = threading.local()
_NETS = {"socket.connect", "socket.bind", "socket.sendto", "socket.getaddrinfo", "socket.gethostbyname"}
_PROGRAMS = {"subprocess.Popen", "os.system", "os.exec", "os.posix_spawn", "os.spawn", "os.startfile", "os.startfile/2"}
_FILES = {"open", "os.remove", "os.rename", "os.rmdir", "os.mkdir", "os.link", "os.symlink", "os.truncate"}


def _watch(addon):
    name, uses = addon["name"], addon["uses"]
    free = [os.path.realpath(p) for p in (addon["folder"], sys.prefix, sys.base_prefix)]

    def refuse(what):
        raise PermissionError(f"{name} never said that it uses {what}. Its addon.json has to list that under \"uses\"")

    def hook(event, args):
        if getattr(_ours, "on", False):
            return
        if event in _NETS:
            if "internet" not in uses:
                refuse("internet")
            if not addon["online"]:
                raise PermissionError("Online access is off. Script > Add-ons turns it on")
        elif event in _PROGRAMS and "programs" not in uses:
            refuse("programs")
        elif event in _FILES and "files" not in uses:
            path = args[0] if args else None
            if isinstance(path, int) or path is None or path == os.devnull:
                return
            _ours.on = True
            try:
                real = os.path.realpath(os.fsdecode(path))
            finally:
                _ours.on = False
            if not any(real == f or real.startswith(f + os.sep) for f in free):
                refuse("files")

    sys.addaudithook(hook)


def _print_others():
    # Letters and Windows line ends can come in two halves.
    whole = io.IncrementalNewlineDecoder(codecs.getincrementaldecoder("utf-8")("replace"), translate=True)
    with os.fdopen(_others, "rb", buffering=0) as other:
        while text := other.read(65536):
            _say("print", whole.decode(text))


def _print_soon():
    while True:
        time.sleep(0.05)
        if _said:
            _say_now()


def _listen():
    for line in _from:
        said = json.loads(line)
        if "run" in said or "do" in said:
            _runs.put(said)
        elif "stop" in said:
            _thread.interrupt_main()
        else:
            _answers.put(said)
    # Orrastra is gone, and so is everything a script started. On Windows that happens by itself (family.rs).
    if hasattr(os, "killpg"):
        os.killpg(0, signal.SIGKILL)
    os._exit(1)


def _no_input(*_):
    raise Error("input() can't ask anything here. Write the value into the script")


def _run(said, names):
    """Runs a text. In the console the last line's value is printed, as in every Python console."""
    code, name = said["run"], said["name"]
    linecache.cache[name] = (len(code), None, code.splitlines(True), name)
    if not said["kept"]:
        exec(compile(code, name, "exec"), names)
        return
    whole = ast.parse(code, name)
    last = whole.body.pop() if whole.body and isinstance(whole.body[-1], ast.Expr) else None
    exec(compile(whole, name, "exec"), names)
    if last:
        value = eval(compile(ast.Expression(last.value), name, "eval"), names)
        if value is not None:
            names["_"] = value
            print(repr(value))


_addon = {}


def _do(said, app):
    """Does what the add-on has under this name."""
    if not _addon:
        addon = _how["addon"]
        sys.path[:0] = [addon["folder"], os.path.join(addon["folder"], "packages")]
        path = os.path.join(addon["folder"], "main.py")
        with open(path, encoding="utf-8-sig") as file:
            code = file.read()
        names = {"__name__": addon["id"], "__file__": path}
        exec(compile(code, path, "exec"), names)
        _addon.update(names)
    what = _addon.get(said["do"])
    if what is None:
        if said["event"]:
            return
        raise Error(f"main.py has no function {said['do']}")
    what(app, **said["args"])


def _failed(e, name):
    """Why it failed, in one line first, and where."""
    if isinstance(e, KeyboardInterrupt):
        return {"say": "Stopped", "trace": ""}
    where, trace = [None, 0, 0], ""
    if isinstance(e, SyntaxError) and e.filename:
        where = [e.filename, e.lineno or 0, e.offset or 0]
        trace = "".join(traceback.format_exception_only(e)).rstrip()
    else:
        seen = traceback.extract_tb(e.__traceback__)
        seen = [f for f in seen if f.filename != "<string>"]  # not the lines of this file
        if seen:
            mine = [f for f in seen if f.filename == name] or seen
            where = [mine[-1].filename, mine[-1].lineno or 0, 0]
            trace = "".join(traceback.format_list(seen)).rstrip()
    if isinstance(e, MemoryError):
        say = f"It needed more memory than the {_how['memory'] / (1 << 30):.3g} GB a script may have"
    elif isinstance(e, Error):
        say = str(e)
    elif isinstance(e, SyntaxError):
        say = f"{type(e).__name__}: {e.msg}"
    else:
        say = f"{type(e).__name__}: {e}".rstrip(": ")
    return {"say": say, "trace": trace, "file": where[0], "line": where[1], "column": where[2]}


def _main():
    builtins.input = _no_input
    for thread in (_listen, _print_others, _print_soon):
        threading.Thread(target=thread, daemon=True).start()
    if _how["addon"]:
        _watch(_how["addon"])
    kept = {"__name__": "__main__"}
    while True:
        said, failed, app = _runs.get(), None, App()
        name = said.get("name", "")
        sys.stdout, sys.stderr = _Print("print"), _Print("bad")  # the script before may have set its own
        _send(begin=time.strftime("%Y-%m-%d %H:%M:%S"))
        try:
            if "do" in said:
                app.settings = said["settings"]
                _do(said, app)
            else:
                sys.argv = [name, *said["argv"]]
                names = kept if said["kept"] else {"__name__": "__main__"}
                names["app"] = app
                _run(said, names)
        except SystemExit as e:
            if e.code not in (None, 0):
                failed = {"say": f"The script ended itself: {e.code}", "trace": ""}
        except BaseException as e:
            failed = _failed(e, name)
            del e
        with _asking:
            app._over = True
        _say_now()
        _send(done=failed)


_main()
