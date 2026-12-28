"""Tracetium live link for Fusion (QUEUE Q-237 step 3b): the boards of a Tracetium project or multi-board assembly in
the open design, updated after every save.

UNPROVEN in Fusion itself: written from the public API reference and tested against a stand-in for that API.

A worker thread watches the files and runs `tracetium --mcad-snapshot`; it never touches Fusion, it only fires a custom
event. The event is handled on Fusion's main thread, which changes the design. The project is only read.
MIT OR Apache-2.0.
"""

import json
import os
import queue
import threading
import time
import traceback

import adsk.core
import adsk.fusion

from . import link_core as core

EVENT = "TracetiumLiveLinkSnapshot"
GROUP = "Tracetium"  # attributes of the design: which project it shows, which board an occurrence is
BUTTONS = [
    ("TracetiumLinkBoards", "Link Tracetium Boards…", "Choose a project or assembly and show its boards in this design"),
    ("TracetiumUpdateBoards", "Update Tracetium Boards", "Read the linked project again"),
    ("TracetiumUnlinkBoards", "Unlink Tracetium Boards", "Stop following the project; the boards stay in the design"),
]
PANEL = "SolidScriptsAddinsPanel"

app = None
ui = None
link = None
handlers = []  # Fusion keeps no reference to a handler


def settings_file():
    return os.path.join(os.path.dirname(os.path.abspath(__file__)), "settings.json")


def read_program():
    try:
        with open(settings_file(), encoding="utf-8") as f:
            stored = json.load(f).get("program")
    except (OSError, ValueError, AttributeError):
        stored = None
    return core.find_program(stored)


def store_program(program):
    try:
        with open(settings_file(), "w", encoding="utf-8") as f:
            json.dump({"program": program}, f)
    except OSError:
        pass  # asked again next time


def active_design():
    try:
        return adsk.fusion.Design.cast(app.activeProduct)
    except RuntimeError:  # nothing is open, or Fusion is still starting
        return None


def linked_project(design):
    a = design.rootComponent.attributes.itemByName(GROUP, "project")
    return a.value if a else None


def log(text):
    app.log("Tracetium: " + text)


class Link:
    """The worker thread and what it found."""

    def __init__(self):
        self.follower = core.Follower()
        self.found = queue.Queue()
        self.stopping = threading.Event()
        self.thread = threading.Thread(target=self.work, daemon=True)

    def work(self):
        while not self.stopping.wait(core.POLL_SECONDS):
            try:
                news = self.follower.poll(time.monotonic())
            except Exception:  # the thread must live on; the text reaches the user
                news = core.LinkError(traceback.format_exc(limit=1))
            if news is not None:
                self.empty()  # an older one is of no use any more
                self.found.put(news)
            if not self.found.empty():
                app.fireCustomEvent(EVENT, "")
        self.empty()

    def empty(self):
        while True:
            try:
                news = self.found.get_nowait()
            except queue.Empty:
                return
            if isinstance(news, dict):
                core.remove_folder(news["folder"])

    def show_active(self):
        """Follows the project of the design in front."""
        design = active_design()
        project = linked_project(design) if design else None
        program = read_program() if project else None
        if project and program:
            self.follower.again()
            self.follower.follow(program, project)
        else:
            self.follower.stop()


class OnSnapshot(adsk.core.CustomEventHandler):
    def notify(self, args):
        guarded(self.take)

    def take(self):
        # a command in progress is the user's: the worker fires again in a moment
        if ui.activeCommand != "SelectCommand":
            return
        # another workspace, such as Manufacture, is in front: wait until the design is back
        design = active_design()
        if not design:
            return
        try:
            latest = link.found.get_nowait()
        except queue.Empty:
            return
        if isinstance(latest, core.LinkError):
            ui.messageBox("The linked Tracetium boards were not updated:\n{}".format(latest))
            return
        try:
            if linked_project(design) == latest["project"]:
                show(design, latest)
        finally:
            core.remove_folder(latest["folder"])


class OnActivated(adsk.core.DocumentEventHandler):
    def notify(self, args):
        guarded(link.show_active)


class OnStarted(adsk.core.ApplicationEventHandler):
    def notify(self, args):
        guarded(ready)


class OnCreated(adsk.core.CommandCreatedEventHandler):
    def __init__(self, action):
        super().__init__()
        self.action = action

    def notify(self, args):
        guarded(self.action)


def guarded(action):
    """An error in a handler is shown, it never leaves Fusion in the middle of something without a word."""
    try:
        action()
    except Exception:
        if ui:
            ui.messageBox("Tracetium live link:\n{}".format(traceback.format_exc()))


def matrix(place):
    m = adsk.core.Matrix3D.create()
    m.setWithArray(core.matrix_cm(place))
    return m


def board_occurrences(design):
    """`{board_id: occurrence}` of the boards this add-in put into the design."""
    found = {}
    occurrences = design.rootComponent.occurrences
    for i in range(occurrences.count):
        o = occurrences.item(i)
        a = o.attributes.itemByName(GROUP, "board")
        if a:
            found[a.value] = o
    return found


def stored(occurrence, name):
    a = occurrence.attributes.itemByName(GROUP, name)
    return a.value if a else ""


def fill(design, occurrence, board):
    """Puts the STEP file of the board into the component of `occurrence`, in place of what an earlier one left."""
    component = occurrence.component
    old = [c.item(i) for c in (component.occurrences, component.bRepBodies) for i in range(c.count)]
    options = app.importManager.createSTEPImportOptions(board["file"])
    options.isViewFit = False
    if not app.importManager.importToTarget(options, component):
        raise core.LinkError("Fusion could not import {}".format(os.path.basename(board["file"])))
    # only now: a failed import leaves the board as it was
    for o in old:
        o.deleteMe()
    occurrence.attributes.add(GROUP, "shape", board["shape"])


def show(design, snapshot):
    """Makes the boards in the design the boards of the snapshot. A board that did not change is not touched; what
    goes wrong with one board does not keep the others from being updated."""
    want = core.boards_of(snapshot)
    unusable = core.unusable_boards(snapshot)
    there = board_occurrences(design)
    have = {i: {"shape": stored(o, "shape"), "place": stored(o, "place")} for i, o in there.items()}
    done = []
    failed = ["Board {}: {}".format(name, why) for name, why in unusable.items()]
    for what, name in core.steps(have, want, unusable):
        try:
            change(design, there.get(name), what, name, want.get(name))
            done.append("{} {}".format(what, name))
        except Exception as e:  # Fusion raises RuntimeError, whatever the reason
            failed.append("Board {}: {}".format(name, e))
    if done:
        log("{}: {}".format(snapshot["name"], ", ".join(done)))
        for name, board in want.items():
            for w in board["warnings"]:
                log("{}: {}".format(name, w))
    if failed:
        ui.messageBox("Some linked Tracetium boards were not updated:\n" + "\n".join(failed))


def change(design, occurrence, what, name, board):
    if what == "remove":
        occurrence.deleteMe()
    elif what == "add":
        o = design.rootComponent.occurrences.addNewComponent(matrix(board["place"]))
        o.component.name = "Board " + name
        o.attributes.add(GROUP, "board", name)
        o.attributes.add(GROUP, "place", board["place"])
        fill(design, o, board)
    elif what == "shape":
        fill(design, occurrence, board)
    else:
        occurrence.transform2 = matrix(board["place"])
        occurrence.attributes.add(GROUP, "place", board["place"])
        # a moved occurrence of a design with history jumps back unless its position is captured
        if design.designType == adsk.fusion.DesignTypes.ParametricDesignType and design.snapshots.hasPendingSnapshot:
            design.snapshots.add()


def choose_file(title, filters, folder=None):
    d = ui.createFileDialog()
    d.title = title
    d.filter = filters
    d.isMultiSelectEnabled = False
    if folder:
        d.initialDirectory = folder
    return d.filename if d.showOpen() == adsk.core.DialogResults.DialogOK else None


def link_boards():
    design = active_design()
    if not design:
        ui.messageBox("Open a design first; the boards are shown in it.")
        return
    program = read_program()
    if not program:
        program = choose_file("Where is Tracetium?", "Tracetium (tracetium*);;All files (*.*)")
        if not program:
            return
        store_program(program)
    now = linked_project(design)
    project = choose_file(
        "Link Tracetium Boards", core.PROJECT_FILTER, os.path.dirname(now) if now else None
    )
    if not project:
        return
    design.rootComponent.attributes.add(GROUP, "project", project)
    link.show_active()


def update_boards():
    design = active_design()
    if design and linked_project(design):
        link.show_active()
    else:
        ui.messageBox("This design shows no Tracetium boards yet. Use Link Tracetium Boards… first.")


def unlink_boards():
    design = active_design()
    a = design.rootComponent.attributes.itemByName(GROUP, "project") if design else None
    if a:
        a.deleteMe()
    link.show_active()


def run(context):
    global app, ui, link
    app = adsk.core.Application.get()
    ui = app.userInterface
    guarded(start)


def start():
    global link
    link = Link()
    event = app.registerCustomEvent(EVENT)
    connect(event, OnSnapshot())
    connect(app.documentActivated, OnActivated())
    connect(app.startupCompleted, OnStarted())
    # first of all: whatever fails below, a design that is opened later is followed
    link.thread.start()
    # started together with Fusion, there are no panels and no design yet; `OnStarted` goes on
    if app.isStartupComplete:
        ready()


def ready():
    """What needs a Fusion that has started: the design in front and the buttons."""
    link.show_active()
    panel = ui.allToolbarPanels.itemById(PANEL)
    if not panel:
        raise core.LinkError("Fusion has no panel {}, so the buttons are missing".format(PANEL))
    for (name, title, tip), action in zip(BUTTONS, [link_boards, update_boards, unlink_boards]):
        old = ui.commandDefinitions.itemById(name)
        if old:
            old.deleteMe()
        button = ui.commandDefinitions.addButtonDefinition(name, title, tip)
        connect(button.commandCreated, OnCreated(action))
        panel.controls.addCommand(button)


def connect(event, handler):
    event.add(handler)
    handlers.append((event, handler))


def stop(context):
    guarded(finish)


def finish():
    global link
    if link:
        link.stopping.set()
        # a program that still runs is not waited for; the worker removes its folder when it ends
        link.thread.join(5)
        link = None
    for event, handler in handlers:
        event.remove(handler)
    handlers.clear()
    app.unregisterCustomEvent(EVENT)
    panel = ui.allToolbarPanels.itemById(PANEL)
    for name, _, _ in BUTTONS:
        for thing in (panel and panel.controls.itemById(name), ui.commandDefinitions.itemById(name)):
            if thing:
                thing.deleteMe()
