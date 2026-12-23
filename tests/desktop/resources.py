"""Measures what the real sotyware binary uses in the states it spends its
time in: processor time and memory of the app and its WebKit processes.

usage: resources.py <binary> [seconds per state] [screenshot.png]   (a test-profile build, ADR-027)
Run it on a private display and session bus, e.g. from tests/desktop:
  xvfb-run dbus-run-session python3 resources.py <binary>
with a window manager (openbox) on that display. The tray host is a stub.

States: the Overview in front; hidden in the tray; the Performance page open,
which must tell what was used meanwhile; then with a coin nobody clicks: just
fallen, behind another window that has the focus, after it waited 30 s, and
hidden. About two minutes: the coin's rest and the start take their time. A virtual display draws in software, so the processor
numbers of the states that draw are higher than on a real screen: compare
them between two builds, not with another computer. The run fails if the
hidden app uses more than HIDDEN_LIMIT of one core.
"""
import atexit
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import test_profile as tp  # noqa: E402

HIDDEN_LIMIT = 1.0  # percent of one core
SETTLE = 3
COIN_RESTS = 33  # the coin plays 30 s after the window got the focus
STARTUP = 12  # WebKit goes on drawing for a while after a start or a page change
TICKS = os.sysconf("SC_CLK_TCK")
BIN = os.path.abspath(sys.argv[1])
SECONDS = float(sys.argv[2]) if len(sys.argv) > 2 else 6
FOCUS_THIEF = """
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk
w = Gtk.Window(title="another program")
w.set_default_size(120, 80)
w.show_all()
w.present()
Gtk.main()
"""


def stat(pid):
    with open(f"/proc/{pid}/stat") as f:
        return f.read().rsplit(")", 1)[1].split()


def tree(root):
    """`root` and everything it started."""
    parents = {}
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            parents[int(p)] = int(stat(p)[1])
        except OSError:
            pass
    found = {root}
    while True:
        more = {p for p, parent in parents.items() if parent in found} - found
        if not more:
            return found
        found |= more


def usage(root):
    """{pid: (name, processor seconds, memory in MB, threads)}; memory shared
    by several processes is divided among them (PSS)."""
    out = {}
    for pid in tree(root):
        try:
            s = stat(pid)
            with open(f"/proc/{pid}/comm") as f:
                name = f.read().strip()
            with open(f"/proc/{pid}/smaps_rollup") as f:
                pss = next(int(line.split()[1]) for line in f if line.startswith("Pss:"))
        except OSError:
            continue
        out[pid] = (name, (int(s[11]) + int(s[12])) / TICKS, pss / 1024, int(s[17]))
    return out


def measure(what, root, settle=SETTLE):
    time.sleep(settle)
    before, start = usage(root), time.monotonic()
    time.sleep(SECONDS)
    after, took = usage(root), time.monotonic() - start
    total_cpu = 0.0
    parts = []
    for pid, (name, cpu, mb, threads) in sorted(after.items()):
        percent = 100 * (cpu - before.get(pid, (name, cpu))[1]) / took
        total_cpu += percent
        parts.append(f"{name} {percent:.2f}% {mb:.0f} MB {threads} threads")
    total_mb = sum(u[2] for u in after.values())
    print(f"{what:28} {total_cpu:6.2f} % of a core  {total_mb:6.0f} MB   ({'; '.join(parts)})", flush=True)
    return total_cpu


def nodes(pid):
    found = []

    def walk(n):
        try:
            found.append((n.get_role(), n.get_name() or "", n))
            for i in range(n.get_child_count()):
                c = n.get_child_at_index(i)
                if c:
                    walk(c)
        except GLib.Error:
            pass
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        a = desktop.get_child_at_index(i)
        try:
            if a and a.get_process_id() == pid:
                a.clear_cache()
                walk(a)
        except GLib.Error:
            pass
    return found


def wait(what, f, seconds=70):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        r = f()
        if r:
            return r
        time.sleep(0.5)
    sys.exit(f"FAIL: {what} did not happen in {seconds} s")


def button(pid, start):
    return next((n for role, name, n in nodes(pid) if role == Atspi.Role.PUSH_BUTTON and name.startswith(start)), None)


def press(pid, role, name):
    n = next((n for r, title, n in nodes(pid) if r == role and title == name), None)
    return n is not None and Atspi.Action.do_action(n, 0)


def text(pid):
    out = []
    for _, name, n in nodes(pid):
        try:
            out.append(name or (Atspi.Text.get_text(n, 0, -1) if n.get_text_iface() else ""))
        except GLib.Error:
            pass
    return " ".join(" ".join(out).replace("\ufffc", " ").split())


def main():
    tp.require_test_profile_build(BIN)
    folder = tempfile.mkdtemp(prefix="sotyware-resources-")
    atexit.register(shutil.rmtree, folder, True)
    profile = tp.create(folder, "resources")
    log = open(os.path.join(folder, "app.log"), "wb")
    registrations = os.path.join(folder, "tray")
    helpers = [subprocess.Popen([sys.executable, os.path.join(HERE, "sni_watcher.py"), registrations])]
    time.sleep(1)

    def launch():
        started = time.monotonic()
        p = subprocess.Popen([BIN], env=profile.env(), stdout=log, stderr=subprocess.STDOUT)
        try:
            tp.verify_ack(profile, p.pid, alive=lambda: p.poll() is None)
        except tp.IsolationError:
            p.kill()
            with open(log.name, errors="replace") as f:
                print(f.read()[-3000:], file=sys.stderr)
            raise
        wait("the dashboard", lambda: button(p.pid, "Hide dashboard"))
        print(f"dashboard readable after {time.monotonic() - started:.1f} s", flush=True)
        return p

    def hide_and_measure(what):
        Atspi.Action.do_action(button(app.pid, "Hide dashboard"), 0)
        hidden.append(measure(what, app.pid))

    hidden = []
    app = launch()
    try:
        measure("overview in front", app.pid, STARTUP)
        hide_and_measure("hidden in the tray")
        subprocess.run([BIN], env=profile.env(), stdout=log, stderr=subprocess.STDOUT, timeout=20, check=True)
        wait("the Performance page", lambda: press(app.pid, Atspi.Role.LINK, "Performance"))
        wait("the time in the background", lambda: "while out of sight for" in text(app.pid), 15)
        measure("Performance page open", app.pid, STARTUP)
        if len(sys.argv) > 3:
            subprocess.run(["import", "-window", "root", sys.argv[3]], check=False)
        # The coins are off in a test profile: switched on in its database.
        app.terminate()
        app.wait(15)
        with sqlite3.connect(profile.db("preferences.sqlite3")) as db:
            db.execute("INSERT OR REPLACE INTO feature_preferences VALUES ('gold-coins', 1)")
        app = launch()
        wait("a coin", lambda: button(app.pid, "Collect a coin"))
        measure("a coin just fell", app.pid)
        helpers.append(subprocess.Popen([sys.executable, "-c", FOCUS_THIEF]))
        measure("a coin, another window focused", app.pid)
        thief = helpers.pop()
        thief.terminate()
        thief.wait(5)
        measure("a coin that waited 30 s", app.pid, COIN_RESTS)
        hide_and_measure("a coin, hidden in the tray")
    finally:
        for p in [app, *helpers]:
            p.terminate()
        app.wait(15)
    if max(hidden) > HIDDEN_LIMIT:
        sys.exit(f"FAIL: hidden in the tray, sotyware used {max(hidden):.2f} % of a core (limit {HIDDEN_LIMIT} %)")
    print("PASS: hidden in the tray, sotyware is idle")


main()
