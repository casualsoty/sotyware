"""Drives the manual check (testing.md, steps 1-7, 9 and 11-13) on a real
GNOME desktop on Wayland, without a person.

usage: python3 -I tests/desktop/gnome.py <test-profile binary>

It runs on the logged-in GNOME (Wayland) session with the AppIndicator
extension providing the StatusNotifierWatcher; anything else is refused
(exit 2). The tray is driven with the D-Bus calls the extension itself
makes when a person clicks (StatusNotifierItem.Activate, dbusmenu Event
"clicked"); the window's own title-bar buttons (GTK draws them on Wayland)
and the page are read and pressed through AT-SPI. Dashboard-only mode runs
the same binary on the same compositor inside `dbus-run-session`, a private
session bus without a StatusNotifierWatcher, pointed at the real
accessibility bus; the user's AppIndicator extension is never touched.

What it cannot see: how the shell draws the icon and whether a window it
cannot focus is back on screen (GTK on Wayland never learns that the
compositor minimized it). A check that depends on that is a SKIP or names
what it measured (the window's focus, which the compositor reports).

Isolation (ADR-027): a test-profile build in a fresh profile under a new
temporary folder; the acknowledgement is checked after every launch that
becomes the primary; the user's own sotyware folders are fingerprinted
before and after and must not change. Windows open on the desktop while it
runs (the dashboard and a small GTK window that takes the focus).

Each check prints PASS, FAIL or SKIP; exit 0 without a FAIL, 1 with one.
"""
import atexit
import os
import shutil
import subprocess
import sys
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_profile as tp  # noqa: E402

BIN = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else ""
DASHBOARD_ONLY = "--dashboard-only" in sys.argv[2:]
WATCHER = "org.kde.StatusNotifierWatcher"
COUNTS = {"PASS": 0, "FAIL": 0, "SKIP": 0}
RUNNING = []  # App objects to stop at exit


def report(kind, name, detail=""):
    COUNTS[kind] += 1
    print(f"{kind} {name}" + (f"  [{detail}]" if detail else ""), flush=True)


def check(name, ok, detail=""):
    report("PASS" if ok else "FAIL", name, detail)
    return bool(ok)


# --- AT-SPI -----------------------------------------------------------------

def states(a):
    ss = a.get_state_set()
    return {Atspi.StateType(s).value_nick for s in range(Atspi.StateType.LAST_DEFINED) if ss.contains(s)}


def app_of(pid):
    desk = Atspi.get_desktop(0)
    for i in range(desk.get_child_count()):
        a = desk.get_child_at_index(i)
        try:
            if a is not None and a.get_process_id() == pid:
                return a
        except Exception:  # an application leaving the bus while we look
            pass
    return None


def walk(a, depth=45):
    if a is None or depth < 0:
        return
    yield a
    try:
        n = a.get_child_count()
    except Exception:
        return
    for i in range(n):
        yield from walk(a.get_child_at_index(i), depth - 1)


def find(pid, role, name=None):
    """The first match, preferring one on screen (a list may scroll)."""
    hits = []
    for a in walk(app_of(pid)):
        try:
            if a.get_role_name() == role and (name is None or a.get_name() == name):
                if "showing" in states(a):
                    return a
                hits.append(a)
        except Exception:
            pass
    return hits[0] if hits else None


def text_of(a):
    try:
        n = Atspi.Text.get_character_count(a)
        return Atspi.Text.get_text(a, 0, n) if n > 0 else ""
    except Exception:
        return ""


def page_text_contains(pid, needle):
    for a in walk(app_of(pid)):
        try:
            if a.get_role_name() in ("paragraph", "status bar", "alert", "section", "label"):
                t = text_of(a)
                if needle.lower() in t.lower():
                    return t
        except Exception:
            pass
    return None


def press(a):
    act = a.get_action_iface()
    if act is None or act.get_n_actions() == 0:
        raise RuntimeError(f"{a.get_role_name()} {a.get_name()!r} has no action")
    act.do_action(0)


def wait_for(fn, timeout=8.0):
    end = time.time() + timeout
    while time.time() < end:
        try:
            r = fn()
            if r:
                return r
        except Exception:  # the tree changes while the page updates
            pass
        time.sleep(0.2)
    return None


# --- D-Bus (through gdbus, as the shell extension would call) ----------------

def gcall(dest, path, method, *args):
    r = subprocess.run(["gdbus", "call", "--session", "--dest", dest, "--object-path", path,
                        "--method", method, "--", *args], capture_output=True, text=True, timeout=10)
    return r.returncode, (r.stdout + r.stderr).strip()


def watcher_items():
    rc, out = gcall(WATCHER, "/StatusNotifierWatcher", "org.freedesktop.DBus.Properties.Get",
                    WATCHER, "RegisteredStatusNotifierItems")
    return out if rc == 0 else ""


def pids():
    r = subprocess.run(["pgrep", "-x", "sotyware"], capture_output=True, text=True)
    return sorted(int(p) for p in r.stdout.split())


# --- the app ------------------------------------------------------------------

class App:
    def __init__(self, prof, log):
        self.prof = prof
        self.logpath = log
        with open(log, "w") as f:
            self.p = subprocess.Popen([BIN], env=prof.env(), stdout=f, stderr=subprocess.STDOUT)
        RUNNING.append(self)
        tp.verify_ack(prof, self.p.pid, alive=lambda: self.p.poll() is None)
        self.pid = self.p.pid
        # ksni registers a well-known name with the process id (tray-icon's id 1)
        self.item = f"org.kde.StatusNotifierItem-{self.pid}-1"
        wait_for(lambda: self.frame(), 20)

    def frame(self):
        app = app_of(self.pid)
        if app is None:
            return None
        for i in range(app.get_child_count()):
            c = app.get_child_at_index(i)
            if c is not None and c.get_role_name() == "frame":
                return c
        return None

    def fs(self):
        f = self.frame()
        return states(f) if f is not None else set()

    def shown(self):
        return {"showing", "visible"} <= self.fs()

    def active(self):
        return "active" in self.fs()

    def press(self, role, name):
        a = wait_for(lambda: find(self.pid, role, name))
        if a is None:
            raise RuntimeError(f"no {role} {name!r} on the page")
        press(a)

    def menu(self, ident):
        return gcall(self.item, "/MenuBar", "com.canonical.dbusmenu.Event", str(ident), "clicked", "<0>", "0")

    def second_launch(self):
        return subprocess.run([BIN], env=self.prof.env(), capture_output=True, text=True, timeout=30).returncode

    def registered(self):
        return self.item in watcher_items()

    def wait_exit(self, timeout=15):
        try:
            return self.p.wait(timeout)
        except subprocess.TimeoutExpired:
            return None

    def log(self):
        with open(self.logpath) as f:
            return f.read()


def stop_all():
    for a in RUNNING:
        if a.p.poll() is None:
            a.p.terminate()
            try:
                a.p.wait(10)
            except subprocess.TimeoutExpired:
                a.p.kill()


def focus_taker():
    code = ("import gi; gi.require_version('Gtk','3.0'); from gi.repository import Gtk;"
            "w=Gtk.Window(title='sotyware-test-focus'); w.set_default_size(400,300);"
            "w.connect('destroy', Gtk.main_quit); w.show_all(); w.present(); Gtk.main()")
    return subprocess.Popen([sys.executable, "-I", "-c", code])


def feature(app, label):
    """(checked, the feature's row text) in Settings › Features."""
    box = find(app.pid, "check box", label)
    row = next((a.get_name() for a in walk(app_of(app.pid))
                if a.get_role_name() == "list item" and (a.get_name() or "").startswith(label + " ")), "")
    return ("checked" in states(box)) if box is not None else None, row


def open_features(app):
    app.press("link", "Settings")
    app.press("page tab", "Features")
    wait_for(lambda: find(app.pid, "check box", "Scheduled backups"))


def switch_feature(app, label, want):
    app.press("check box", label)
    return wait_for(lambda: want in feature(app, label)[1], 10)


def errors_on_page(app):
    out = []
    for a in walk(app_of(app.pid)):
        try:
            if a.get_role_name() == "alert":
                out.append(text_of(a) or a.get_name())
        except Exception:
            pass
    return out


# --- tray mode ------------------------------------------------------------------

def tray_mode(work):
    prof = tp.create(work, "gnome-tray")
    atexit.register(lambda: os.path.exists(prof.root) and tp.remove(prof))
    logs = []

    def start():
        logs.append(os.path.join(work, f"tray-{len(logs) + 1}.log"))
        return App(prof, logs[-1])

    app = start()
    # 1: icon, menu, hide, Open Dashboard
    check("1 the tray item is registered with GNOME's watcher", wait_for(app.registered, 10))
    _, layout = gcall(app.item, "/MenuBar", "com.canonical.dbusmenu.GetLayout", "0", "-1", "[]")
    check("1 the menu is exactly Open Dashboard, Quit",
          layout.count("'label'") == 2 and -1 < layout.find("'Open Dashboard'") < layout.find("'Quit'"), layout)
    _, tip = gcall(app.item, "/StatusNotifierItem", "org.freedesktop.DBus.Properties.Get",
                   "org.kde.StatusNotifierItem", "ToolTip")
    check("1 the tooltip names sotyware", "sotyware" in tip.rsplit("]", 1)[-1], tip.rsplit("]", 1)[-1][:60])
    _, pix = gcall(app.item, "/StatusNotifierItem", "org.freedesktop.DBus.Properties.Get",
                   "org.kde.StatusNotifierItem", "IconPixmap")
    check("1 the item carries an icon (pixmap, not blank)", "(32, 32," in pix and pix.count("0xff") > 100)
    check("1 the dashboard is shown and focused at start", wait_for(lambda: app.shown() and app.active(), 10), str(app.fs()))
    app.press("button", "Hide dashboard")
    check("1 Hide dashboard hides it", wait_for(lambda: not app.shown(), 5), str(app.fs()))
    check("1 the tray item stays and the process runs", app.registered() and app.p.poll() is None)
    app.menu(1)
    check("1 tray › Open Dashboard shows it, focused", wait_for(lambda: app.shown() and app.active(), 5), str(app.fs()))
    check("1 the same window (same process, page still there)",
          pids() == [app.pid] and find(app.pid, "heading", "Overview") is not None)
    app.press("button", "Hide dashboard")
    wait_for(lambda: not app.shown(), 5)
    rc, out = gcall(app.item, "/StatusNotifierItem", "org.kde.StatusNotifierItem.Activate", "0", "0")
    check("1 a left click (Activate) shows it, focused",
          rc == 0 and wait_for(lambda: app.shown() and app.active(), 5), f"{out} {app.fs()}")

    # 2: second launch while shown
    rc = app.second_launch()
    check("2 a second launch exits 0", rc == 0, str(rc))
    check("2 one process, one tray item", pids() == [app.pid] and watcher_items().count(f"-{app.pid}-") == 1, str(pids()))
    check("2 the dashboard is still shown", app.shown())

    # 3: another program has the focus
    other = focus_taker()
    try:
        if not check("3 setup: another window takes the focus", wait_for(lambda: not app.active(), 8)):
            raise RuntimeError("could not move the focus away")
        rc = app.second_launch()
        check("3 a second launch exits 0", rc == 0, str(rc))
        if wait_for(app.active, 5):
            report("PASS", "3 the dashboard gets the focus")
        else:
            # GNOME refuses focus without an activation token and shows a
            # "… is ready" notification, which AT-SPI cannot see.
            report("SKIP", "3 the dashboard did not get the focus; GNOME shows a notification instead (not observable here)")
    finally:
        other.terminate()
        other.wait(10)

    # 4: minimized
    app.press("button", "Minimize")
    time.sleep(1.5)
    rc = app.second_launch()
    check("4 a second launch exits 0", rc == 0, str(rc))
    check("4 a second launch restores the minimized dashboard (focused)", wait_for(app.active, 5), str(app.fs()))
    app.menu(1)
    check("4 tray › Open Dashboard restores the minimized dashboard (focused)", wait_for(app.active, 5), str(app.fs()))

    # 5 and 6: the window's close button, again and again
    for n in (1, 2, 3):
        app.press("button", "Close")
        check(f"5 ✕ hides it, the process runs (round {n})",
              wait_for(lambda: not app.shown(), 5) and app.p.poll() is None, str(app.fs()))
        rc = app.second_launch()
        check(f"5 a second launch shows it again (round {n})", rc == 0 and wait_for(app.shown, 5), f"rc={rc} {app.fs()}")
        check(f"6 exactly one process (round {n})", pids() == [app.pid], str(pids()))

    # 9: a feature switch, saved across restarts
    open_features(app)
    on, row = feature(app, "Scheduled backups")
    check("9 Scheduled backups is Running and checked", on is True and " Running " in row, row[:50])
    check("9 unchecked: Disabled, no error", switch_feature(app, "Scheduled backups", " Disabled ")
          and not errors_on_page(app), str(errors_on_page(app)))
    check("9 checked again: Running", switch_feature(app, "Scheduled backups", " Running "))
    switch_feature(app, "Scheduled backups", " Disabled ")

    # Wayland: the autoclicker is refused with its reason; the overlay runs (without shortcuts)
    check("Wayland: turning the autoclicker on fails with the Wayland reason",
          switch_feature(app, "Autoclicker", " Failed ") and "Wayland" in feature(app, "Autoclicker")[1],
          feature(app, "Autoclicker")[1][-160:])
    check("Wayland: the notes overlay runs", switch_feature(app, "Gaming notes overlay", " Running "))
    open_features(app)  # the overlay's first start may have moved the focus
    for label in ("Autoclicker", "Gaming notes overlay"):
        if feature(app, label)[0]:
            switch_feature(app, label, " Disabled ")
    check("Wayland: both switched off again",
          feature(app, "Autoclicker")[0] is False and feature(app, "Gaming notes overlay")[0] is False)

    # 7: Quit, start again; 9 continued
    item = app.item
    app.menu(2)
    check("7 tray › Quit ends the process with 0", app.wait_exit() == 0)
    check("7 the tray item is gone", wait_for(lambda: item not in watcher_items(), 5))
    check("7 no sotyware process is left", pids() == [], str(pids()))
    app = start()
    check("7 it starts again normally", wait_for(app.shown, 10) and wait_for(app.registered, 10))
    open_features(app)
    on, row = feature(app, "Scheduled backups")
    check("9 after a restart: still Disabled", on is False and " Disabled " in row, row[:50])
    check("9 no saved-choices warning", page_text_contains(app.pid, "Could not load the saved feature choices") is None)
    switch_feature(app, "Scheduled backups", " Running ")
    app.menu(2)
    check("9 quit 0", app.wait_exit() == 0)
    app = start()
    open_features(app)
    on, row = feature(app, "Scheduled backups")
    check("9 after a restart: Running", on is True and " Running " in row, row[:50])
    app.menu(2)
    check("7 quit 0 again", app.wait_exit() == 0)

    text = "".join(open(p).read() for p in logs)
    unexpected = [line for line in text.splitlines()
                  if line.strip() and not line.startswith("sotyware: test profile ")
                  and not line.startswith("sotyware: feature 'autoclicker' failed to start: This desktop session uses Wayland")]
    check("7 the logs show nothing unexpected", not unexpected, " | ".join(unexpected)[:400])
    tp.remove(prof)


# --- dashboard-only mode (run inside dbus-run-session) ----------------------------

def dashboard_only(work):
    rc, err = gcall(WATCHER, "/StatusNotifierWatcher", "org.freedesktop.DBus.Peer.Ping")
    if rc == 0:
        print("REFUSED: a StatusNotifierWatcher is on this bus; dashboard-only mode runs inside dbus-run-session")
        sys.exit(2)
    prof = tp.create(work, "gnome-dashboard-only")
    atexit.register(lambda: os.path.exists(prof.root) and tp.remove(prof))
    app = App(prof, os.path.join(work, "dashboard-only.log"))
    check("11 the dashboard opens", wait_for(app.shown, 10), str(app.fs()))
    time.sleep(1.5)
    check("11 no Hide dashboard button", find(app.pid, "button", "Hide dashboard") is None)
    note = page_text_contains(app.pid, "No compatible system tray is available")
    check("11 the page says no system tray is available", note is not None)
    log = app.log()
    check("11 the log names dashboard-only mode and the reason",
          "no system tray available (no StatusNotifierWatcher)" in log and "running in dashboard-only mode" in log)
    app.press("button", "Minimize")
    time.sleep(1.5)
    rc = app.second_launch()
    check("12 a second launch exits 0", rc == 0, str(rc))
    check("12 still one process", pids() == [app.pid], str(pids()))
    check("12 the minimized dashboard comes back (focused)", wait_for(app.active, 5), str(app.fs()))
    app.press("button", "Close")
    check("13 ✕ quits with exit status 0", app.wait_exit() == 0)
    check("13 no sotyware process is left", pids() == [], str(pids()))
    tp.remove(prof)


def main():
    if not BIN:
        print(__doc__.split("\n\n")[1])
        sys.exit(2)
    tp.require_test_profile_build(BIN)
    if not DASHBOARD_ONLY:
        desktop = os.environ.get("XDG_CURRENT_DESKTOP", "")
        session = os.environ.get("XDG_SESSION_TYPE", "")
        rc, locked = gcall("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver.GetActive")
        if rc == 0 and "true" in locked:
            # GNOME turns extensions off while locked: no tray host, no input.
            print("REFUSED: the screen is locked; unlock it and run again")
            sys.exit(2)
        if "GNOME" not in desktop.split(":") or session != "wayland" or not watcher_items():
            print(f"REFUSED: needs a GNOME Wayland session with a StatusNotifierWatcher "
                  f"(XDG_CURRENT_DESKTOP={desktop!r}, XDG_SESSION_TYPE={session!r})")
            sys.exit(2)
        if pids():
            print(f"REFUSED: a sotyware process is already running: {pids()}")
            sys.exit(2)
    atexit.register(stop_all)
    dirs = tp.normal_profile_dirs(os.path.expanduser("~"))
    before = tp.fingerprint(dirs)
    work = tempfile.mkdtemp(prefix="sotyware-gnome-")
    try:
        if DASHBOARD_ONLY:
            dashboard_only(work)
        else:
            tray_mode(work)
            rc, a11y = gcall("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus.GetAddress")
            env = dict(os.environ, AT_SPI_BUS_ADDRESS=a11y.split("'")[1]) if rc == 0 else None
            if env is None:
                report("FAIL", "dashboard-only: no accessibility bus address", a11y)
            else:
                r = subprocess.run(["dbus-run-session", "--", sys.executable, "-I", os.path.abspath(__file__),
                                    BIN, "--dashboard-only"], env=env, capture_output=True, text=True, timeout=300)
                for line in r.stdout.splitlines():
                    kind = line.split(" ", 1)[0]
                    if kind in COUNTS:
                        COUNTS[kind] += 1
                        print(line, flush=True)
                if r.returncode not in (0, 1):
                    report("FAIL", "dashboard-only phase", f"exit {r.returncode}: {(r.stdout + r.stderr)[-400:]}")
        stop_all()
        check("the user's own sotyware folders are unchanged", tp.fingerprint(dirs) == before)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{COUNTS['PASS']} passed, {COUNTS['FAIL']} failed, {COUNTS['SKIP']} skipped", flush=True)
    sys.exit(1 if COUNTS["FAIL"] else 0)


if __name__ == "__main__":
    main()
