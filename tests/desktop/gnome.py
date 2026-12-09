"""Drives the manual check (testing.md, steps 1-7 and 9-13) on a real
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
Step 10 (Cloud Storage) runs against the Rust tests' local listing server,
started through cargo (a SKIP without cargo), with the keys in the user's
login keyring under the test profile's namespace, all removed at the end;
it types through a Mutter RemoteDesktop session, only into a focused field
of the active dashboard.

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
        # Asking a widget without the Text interface makes GTK log a CRITICAL.
        if "Text" not in a.get_interfaces():
            return ""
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


# --- step 10: Cloud Storage with GNOME Keyring -------------------------------------

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# serve_listing_for_ui (src-tauri/src/cloud/test_server.rs): its made-up key and bucket
KEY, SECRET, BUCKET = "e2eBrowseKey0000000001", "e2e-Browse-Secret-0123456789", "browse-bucket"
WRONG_SECRET = "e2e-Wrong-Secret-0123456789x"
LABELS = ["Connected", "Invalid credentials", "Access denied", "Bucket unavailable", "Network error",
          "Credential store unavailable", "Credential store locked", "Credentials missing",
          "Configuration problem", "Check failed"]


class Keyboard:
    """Key presses through a Mutter RemoteDesktop session: GNOME's own input
    path for remote desktops, the only one that reaches a Wayland window
    without a portal dialog (XTest and AT-SPI's key synthesis do not, and
    this WebKitGTK exposes no AT-SPI EditableText). They go to whatever has
    the keyboard, so `fill` sends them only while the dashboard and the
    field have the focus. GNOME shows its remote-desktop indicator while
    the session is open."""
    CTRL, BACKSPACE = 0xFFE3, 0xFF08

    def __init__(self):
        import dbus
        self.dbus = dbus
        bus = dbus.SessionBus()
        rd = dbus.Interface(bus.get_object("org.gnome.Mutter.RemoteDesktop", "/org/gnome/Mutter/RemoteDesktop"),
                            "org.gnome.Mutter.RemoteDesktop")
        self.session = dbus.Interface(bus.get_object("org.gnome.Mutter.RemoteDesktop", rd.CreateSession()),
                                      "org.gnome.Mutter.RemoteDesktop.Session")
        self.session.Start()

    def key(self, sym, pressed):
        self.session.NotifyKeyboardKeysym(self.dbus.UInt32(sym), pressed)

    def tap(self, sym):
        self.key(sym, True)
        self.key(sym, False)
        time.sleep(0.02)

    def type(self, value):
        for ch in value:
            if not 0x20 <= ord(ch) <= 0x7E:  # Latin-1 keysyms are the code points
                raise ValueError("only printable ASCII is typed")
            self.tap(ord(ch))

    def clear(self):
        self.key(self.CTRL, True)
        self.tap(ord("a"))
        self.key(self.CTRL, False)
        self.tap(self.BACKSPACE)

    def close(self):
        try:
            self.session.Stop()
        except Exception:  # already gone with the bus
            pass


def page_text(pid):
    out = []
    for a in walk(app_of(pid)):
        try:
            t = text_of(a)
            if t:
                out.append(t)
        except Exception:
            pass
    return "\n".join(out)


def char_count(a):
    """A field's length; WebKit answers it for a password field too, which
    does not list the Text interface."""
    try:
        return Atspi.Text.get_character_count(a)
    except Exception:
        return -1


def fill(app, kb, name, value):
    """Types `value` into the field `name` (cleared first), only while the
    dashboard is active and the field focused; whether it then holds as
    many characters (a password field shows no text). A dashboard that
    lost the focus is brought back by a second launch, as a person would."""
    def field():
        return next((a for a in walk(app_of(app.pid)) if a.get_role_name() in ("entry", "password text")
                     and a.get_name() == name and "showing" in states(a)), None)

    f = wait_for(field, 5)
    if f is None:
        print(f"  no field {name!r}", flush=True)
        return False
    for _ in range(3):
        if not app.active():
            app.second_launch()
            wait_for(app.active, 5)
        f = field() or f
        Atspi.Component.grab_focus(f)
        if wait_for(lambda: app.active() and "focused" in states(f), 3):
            break
    else:
        print(f"  {name!r}: no focus (dashboard active: {app.active()}, field: {sorted(states(f))}); "
              "nothing typed", flush=True)
        return False
    kb.clear()
    if not wait_for(lambda: char_count(f) == 0, 3):
        return False
    if not (app.active() and "focused" in states(f)):
        return False
    kb.type(value)
    return bool(wait_for(lambda: char_count(f) == len(value), 5))


def account_item(app, label):
    """The account list item whose name is `label`."""
    for a in walk(app_of(app.pid)):
        try:
            if a.get_role_name() == "list item" and any(text_of(c) == label for c in walk(a, 6)):
                return a
        except Exception:
            pass
    return None


def account_press(app, label, button):
    item = wait_for(lambda: account_item(app, label))
    b = item and next((a for a in walk(item, 10) if a.get_role_name() == "button" and a.get_name() == button), None)
    if b is None:
        return False
    press(b)
    return True


def status_of(app, label):
    item = account_item(app, label)
    t = " ".join(text_of(a) for a in walk(item, 10)) if item is not None else ""
    if "Checking connection" in t:
        return None
    return next((s for s in LABELS + ["Not checked yet"] if s in t), None)


def run_check(app, label):
    if not account_press(app, label, "Check connection"):
        return None
    time.sleep(0.3)
    wait_for(lambda: status_of(app, label) not in (None, "Not checked yet"), 60)
    return status_of(app, label)


def submit_form(app, kb, values, button, notice):
    for field, value in values:
        if not fill(app, kb, field, value):
            print(f"  could not fill {field!r}", flush=True)
            return False
    app.press("button", button)
    return bool(wait_for(lambda: notice in page_text(app.pid), 30))


def secret_service():
    import dbus
    return dbus.Interface(dbus.SessionBus().get_object("org.freedesktop.secrets", "/org/freedesktop/secrets"),
                          "org.freedesktop.Secret.Service")


def keyring(prof, account_id):
    """(items, stored values) of an account's entry in this profile's namespace
    of the login keyring; values are compared, never printed."""
    import dbus
    svc = secret_service()
    unlocked, locked = svc.SearchItems({"service": tp.CREDENTIAL_SERVICE,
                                        "username": prof.credential_user(account_id)})
    values = []
    if unlocked:
        _, session = svc.OpenSession("plain", dbus.String("", variant_level=1))
        values = [bytes(s[2]).decode() for s in svc.GetSecrets(unlocked, session).values()]
    return list(unlocked) + list(locked), values


def stored(key_id, secret):
    return [f"sotyware-s3-credentials-v1\n{key_id}\n{secret}"]


def remove_leftovers(prof):
    """Deletes any entry this profile left in the keyring (its nonce's namespace only)."""
    import dbus
    svc = secret_service()
    unlocked, locked = svc.SearchItems({"service": tp.CREDENTIAL_SERVICE})
    gone = 0
    for path in list(unlocked) + list(locked):
        item = dbus.Interface(dbus.SessionBus().get_object("org.freedesktop.secrets", path),
                              "org.freedesktop.DBus.Properties")
        attrs = item.Get("org.freedesktop.Secret.Item", "Attributes")
        if str(attrs.get("username", "")).startswith(prof.credential_user_prefix):
            dbus.Interface(dbus.SessionBus().get_object("org.freedesktop.secrets", path),
                           "org.freedesktop.Secret.Item").Delete()
            gone += 1
    return gone


def db_rows(prof):
    import sqlite3
    with sqlite3.connect(f"file:{prof.db('cloud-accounts.sqlite3')}?mode=ro", uri=True) as db:
        return db.execute("SELECT account_id, label, provider, region, endpoint FROM storage_accounts "
                          "ORDER BY account_id").fetchall()


def start_server(work):
    """serve_listing_for_ui through cargo (as cloud-ui.sh): (process, endpoint, control file)."""
    control = os.path.join(work, "listing-server")
    log = open(os.path.join(work, "listing-server.log"), "w")
    p = subprocess.Popen(["cargo", "test", "--quiet", "--lib", "cloud::test_server::serve_listing_for_ui",
                          "--", "--ignored", "--nocapture"], cwd=os.path.join(REPO, "src-tauri"),
                         env=dict(os.environ, SOTYWARE_UI_SERVER_FILE=control), stdout=log, stderr=subprocess.STDOUT)
    endpoint = wait_for(lambda: os.path.exists(control) and open(control).read().strip(), 900)
    return p, endpoint, control


def stop_server(server):
    p, _, control = server
    if p.poll() is not None:
        return p.returncode
    if os.path.exists(control):
        os.remove(control)
    try:
        return p.wait(60)
    except subprocess.TimeoutExpired:
        p.kill()
        return None


def cloud_storage(work):
    if shutil.which("cargo") is None:
        report("SKIP", "10 Cloud Storage: needs cargo to run the local S3 server (serve_listing_for_ui)")
        return
    try:
        kb = Keyboard()
    except Exception as e:  # dbus.exceptions.DBusException: no Mutter, or inhibited while locked
        report("FAIL", "10 setup: no remote-desktop input from Mutter", str(e)[:200])
        return
    atexit.register(kb.close)
    server = start_server(work)
    atexit.register(lambda: stop_server(server))
    if not server[1]:
        report("FAIL", "10 setup: the local S3 server did not start", f"see {work}/listing-server.log")
        stop_server(server)
        return
    endpoint = server[1]
    prof = tp.create(work, "gnome-cloud")
    atexit.register(lambda: os.path.exists(prof.root) and tp.remove(prof))
    atexit.register(lambda: remove_leftovers(prof))
    logs = []

    def start():
        logs.append(os.path.join(work, f"cloud-{len(logs) + 1}.log"))
        return App(prof, logs[-1])

    app = start()
    wait_for(lambda: app.shown() and app.active(), 10)
    app.press("link", "Cloud Storage")
    check("10 Cloud Storage: heading and No storage accounts yet",
          wait_for(lambda: "No storage accounts yet." in page_text(app.pid), 10)
          and find(app.pid, "heading", "Cloud Storage") is not None)

    # Add an account: Backblaze B2 is the default provider, its region pre-filled.
    app.press("button", "Add account")
    secret_roles = wait_for(lambda: [a.get_role_name() for a in walk(app_of(app.pid))
                                     if a.get_name() in ("Access key ID", "Secret access key")
                                     and a.get_role_name() in ("entry", "password text")])
    check("10 the key ID and the secret are password fields (dots)", secret_roles == ["password text"] * 2,
          str(secret_roles))
    added = submit_form(app, kb, [("Name", "Photos"), ("Bucket", BUCKET), ("Custom endpoint (optional)", endpoint),
                                  ("Access key ID", KEY), ("Secret access key", SECRET)],
                        "Add account", "Added Photos")
    check("10 Add account (typed through GNOME's remote-desktop input)", added)
    rows = db_rows(prof)
    check("10 listed as Backblaze B2 with the pre-filled region eu-central-003 and the endpoint",
          rows == [("photos", "Photos", "backblaze-b2", "eu-central-003", endpoint)]
          and all(s in page_text(app.pid) for s in ("Backblaze B2", BUCKET, "eu-central-003", endpoint)), str(rows))
    items, values = keyring(prof, "photos")
    check("10 the key is in GNOME Keyring (login collection), exactly as typed",
          len(items) == 1 and values == stored(KEY, SECRET), f"{len(items)} entries")
    raw = open(prof.db("cloud-accounts.sqlite3"), "rb").read()
    check("10 neither the key ID nor the secret is in cloud-accounts.sqlite3 or on the page",
          KEY.encode() not in raw and SECRET.encode() not in raw
          and KEY not in page_text(app.pid) and SECRET not in page_text(app.pid))
    check("10 Check connection: Connected", run_check(app, "Photos") == "Connected", str(status_of(app, "Photos")))

    # Edit the name only: saved without the key.
    ok = account_press(app, "Photos", "Edit") and wait_for(lambda: find(app.pid, "button", "Save changes"))
    ok = ok and submit_form(app, kb, [("Name", "Family photos")], "Save changes", "Saved Family photos.")
    check("10 the name alone is saved without asking for the key",
          ok and db_rows(prof)[0][1] == "Family photos" and keyring(prof, "photos")[1] == stored(KEY, SECRET))

    def edit(values, replace_key):
        if not (account_press(app, "Family photos", "Edit") and wait_for(lambda: find(app.pid, "button", "Save changes"))):
            return False
        if replace_key:
            app.press("check box", "Replace access key")
            if not wait_for(lambda: find(app.pid, "password text", "Secret access key")):
                return False
        return submit_form(app, kb, values, "Save changes", "Saved Family photos.")

    ok = edit([("Access key ID", KEY), ("Secret access key", WRONG_SECRET)], True)
    check("10 Replace access key with a wrong secret: one entry, the new value",
          ok and keyring(prof, "photos")[1] == stored(KEY, WRONG_SECRET))
    check("10 Check connection: Invalid credentials", run_check(app, "Family photos") == "Invalid credentials",
          str(status_of(app, "Family photos")))
    ok = edit([("Bucket", "no-such-bucket"), ("Access key ID", KEY), ("Secret access key", SECRET)], True)
    check("10 Check connection on a bucket that does not exist: Bucket unavailable",
          ok and run_check(app, "Family photos") == "Bucket unavailable", str(status_of(app, "Family photos")))
    ok = edit([("Bucket", BUCKET)], False)
    check("10 the bucket set back: Connected", ok and run_check(app, "Family photos") == "Connected",
          str(status_of(app, "Family photos")))
    rc = stop_server(server)
    check("10 the server was only read (HeadBucket, ListObjectsV2; it checks this itself)", rc == 0, f"exit {rc}")
    check("10 with the server gone: Network error", run_check(app, "Family photos") == "Network error",
          str(status_of(app, "Family photos")))

    # A second account at the same provider, then remove the first.
    app.press("button", "Add account")
    added = submit_form(app, kb, [("Name", "Second"), ("Bucket", "soty-second"),
                                  ("Custom endpoint (optional)", endpoint),
                                  ("Access key ID", KEY), ("Secret access key", SECRET)],
                        "Add account", "Added Second")
    check("10 a second account at the same provider: two entries, two keys",
          added and [r[0] for r in db_rows(prof)] == ["photos", "second"]
          and len(keyring(prof, "photos")[0]) == 1 and len(keyring(prof, "second")[0]) == 1)
    ok = account_press(app, "Family photos", "Remove") and wait_for(lambda: find(app.pid, "button", "Remove account"))
    confirm = page_text(app.pid)
    check("10 the confirmation says the bucket and its files are not deleted",
          ok and "are not deleted or changed" in " ".join(confirm.split()))
    if ok:
        app.press("button", "Remove account")
    check("10 removed: gone from the page, the database and the keyring",
          wait_for(lambda: "Removed Family photos" in page_text(app.pid), 30)
          and [r[0] for r in db_rows(prof)] == ["second"] and keyring(prof, "photos")[0] == [])

    # Quit and start again: the remaining account is there.
    app.menu(2)
    check("10 Quit exits 0", app.wait_exit() == 0)
    app = start()
    wait_for(lambda: app.shown(), 10)
    app.press("link", "Cloud Storage")
    listed = wait_for(lambda: account_item(app, "Second"), 15)
    status = wait_for(lambda: status_of(app, "Second"), 60)
    check("10 after a restart the remaining account is listed", listed is not None and keyring(prof, "second")[1]
          == stored(KEY, SECRET), f"status {status}")
    print(f"  after the restart Second shows {status!r} (the startup check, ADR-046; nothing listens there)",
          flush=True)
    ok = account_press(app, "Second", "Remove") and wait_for(lambda: find(app.pid, "button", "Remove account"))
    if ok:
        app.press("button", "Remove account")
    check("10 clean-up: the last account removed, nothing of this profile left in the keyring",
          ok and wait_for(lambda: "Removed Second" in page_text(app.pid), 30) and remove_leftovers(prof) == 0)
    report("SKIP", "10 a locked keyring's unlock prompt (it needs the user's password; the virtual-display test "
           "covers a locked keyring)")
    app.menu(2)
    check("10 Quit exits 0 again", app.wait_exit() == 0)
    kb.close()
    text = "".join(open(p).read() for p in logs)
    unexpected = [ln for ln in text.splitlines() if ln.strip() and not ln.startswith("sotyware: test profile ")]
    check("10 the logs show nothing unexpected", not unexpected, " | ".join(unexpected)[:400])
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
            cloud_storage(work)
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
