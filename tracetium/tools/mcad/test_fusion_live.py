#!/usr/bin/env python3
"""The Fusion add-in against a stand-in for the parts of the Fusion API it uses, with the real Tracetium program.

Usage: test_fusion_live.py <tracetium program> <empty folder>
The stand-in only does what the public API reference says; it proves the add-in's logic, not Fusion itself.
"""

import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import types

PROGRAM, WORK = sys.argv[1], pathlib.Path(sys.argv[2])
sys.dont_write_bytecode = True
# the add-in's temporary folders, to see that none is left
tempfile.tempdir = str(WORK / "tmp")
os.mkdir(tempfile.tempdir)


class Things:
    """A collection of the API: count and item(i)."""

    def __init__(self):
        self.list = []

    @property
    def count(self):
        return len(self.list)

    def item(self, i):
        return self.list[i]


class Attributes:
    def __init__(self):
        self.values = {}

    def add(self, group, name, value):
        assert isinstance(value, str)
        a = types.SimpleNamespace(value=value, deleteMe=lambda: self.values.pop((group, name)))
        self.values[group, name] = a

    def itemByName(self, group, name):
        return self.values.get((group, name))


class Occurrence:
    def __init__(self, owner, matrix):
        self.owner, self.attributes, self.component = owner, Attributes(), Component()
        self._matrix = matrix

    @property
    def transform2(self):
        return self._matrix

    @transform2.setter
    def transform2(self, m):
        self._matrix = m
        design.snapshots.hasPendingSnapshot = True

    def deleteMe(self):
        self.owner.list.remove(self)


class Occurrences(Things):
    def addNewComponent(self, matrix):
        self.list.append(Occurrence(self, matrix))
        return self.list[-1]


class Component:
    def __init__(self):
        self.name, self.attributes = "", Attributes()
        self.occurrences, self.bRepBodies = Occurrences(), Things()


class Matrix:
    def setWithArray(self, numbers):
        assert len(numbers) == 16 and all(isinstance(v, float) for v in numbers)
        self.numbers = numbers


class Snapshots:
    hasPendingSnapshot, taken = False, 0

    def add(self):
        assert self.hasPendingSnapshot
        self.hasPendingSnapshot, self.taken = False, self.taken + 1


class Imports:
    log, works = [], True

    def createSTEPImportOptions(self, path):
        return types.SimpleNamespace(path=path, isViewFit=True)

    def importToTarget(self, options, component):
        text = pathlib.Path(options.path).read_text(encoding="utf-8")
        assert text.startswith("ISO-10303-21;")
        self.log.append(pathlib.Path(options.path).name)
        if self.works:
            component.occurrences.addNewComponent(None).text = text
        return self.works


class Event:
    def __init__(self):
        self.handlers = []

    def add(self, h):
        self.handlers.append(h)

    def remove(self, h):
        self.handlers.remove(h)

    def fire(self):
        for h in list(self.handlers):
            h.notify(None)


class Definitions:
    def __init__(self):
        self.known = {}

    def itemById(self, name):
        return self.known.get(name)

    def addButtonDefinition(self, name, title, tip):
        d = types.SimpleNamespace(id=name, commandCreated=Event(), deleteMe=lambda: self.known.pop(name))
        self.known[name] = d
        return d

    def addCommand(self, d):
        self.known[d.id] = types.SimpleNamespace(deleteMe=lambda: self.known.pop(d.id))


class Dialog:
    answer = None

    def showOpen(self):
        self.filename = self.answer
        return 0 if self.answer else 1


class App(types.SimpleNamespace):
    """While Fusion starts it has no active product: asking for it is an error."""

    @property
    def activeProduct(self):
        if not self.isStartupComplete:
            raise RuntimeError("2 : InternalValidationError")
        return self.product

    @activeProduct.setter
    def activeProduct(self, product):
        self.product = product


design = types.SimpleNamespace(rootComponent=Component(), snapshots=Snapshots(), designType="with history")
panel = types.SimpleNamespace(controls=Definitions())
ui = types.SimpleNamespace(
    activeCommand="SelectCommand",
    said=[],
    commandDefinitions=Definitions(),
    allToolbarPanels=types.SimpleNamespace(itemById=lambda name: panel if app.isStartupComplete else None),
    createFileDialog=Dialog,
)
ui.messageBox = ui.said.append
events = {}
app = App(
    userInterface=ui,
    isStartupComplete=False,
    product=design,
    startupCompleted=Event(),
    importManager=Imports(),
    documentActivated=Event(),
    lines=[],
    fired=0,
    registerCustomEvent=lambda name: events.setdefault(name, Event()),
    unregisterCustomEvent=events.pop,
)
app.log = app.lines.append


def fire(name, info):
    app.fired += 1  # Fusion queues the event; the test below handles it on the main thread


app.fireCustomEvent = fire

adsk = types.ModuleType("adsk")
adsk.core, adsk.fusion = types.ModuleType("adsk.core"), types.ModuleType("adsk.fusion")
for base in ("ApplicationEventHandler", "CustomEventHandler", "DocumentEventHandler", "CommandCreatedEventHandler"):
    setattr(adsk.core, base, type(base, (), {}))
adsk.core.Application = types.SimpleNamespace(get=lambda: app)
adsk.core.Matrix3D = types.SimpleNamespace(create=Matrix)
adsk.core.DialogResults = types.SimpleNamespace(DialogOK=0)
adsk.fusion.Design = types.SimpleNamespace(cast=lambda product: product)
adsk.fusion.DesignTypes = types.SimpleNamespace(ParametricDesignType="with history")
sys.modules.update({"adsk": adsk, "adsk.core": adsk.core, "adsk.fusion": adsk.fusion})
# the add-in runs from a copy: it keeps its settings beside itself
shutil.copytree(pathlib.Path(__file__).parent / "tracetium_fusion_live", WORK / "addin" / "tracetium_fusion_live")
sys.path.insert(0, str(WORK / "addin"))

from tracetium_fusion_live import link_core as core  # noqa: E402
from tracetium_fusion_live import tracetium_fusion_live as addin  # noqa: E402

core.POLL_SECONDS = 0.05
core.program_places = lambda: []


def wait(what, seconds=60):
    """Handles fired events as Fusion does when it is idle, until `what` holds."""
    end = time.monotonic() + seconds
    while not what():
        assert time.monotonic() < end, "waited in vain; messages: {} log: {}".format(ui.said, app.lines)
        fired, app.fired = app.fired, 0
        if fired:
            events[addin.EVENT].fire()
        time.sleep(0.02)


def press(button, *answers):
    answers = list(answers)
    Dialog.showOpen = lambda d: (setattr(d, "filename", answers.pop(0)), 0)[1]
    ui.commandDefinitions.itemById(button).commandCreated.fire()
    assert not answers, "not asked for {}".format(answers)


def boards():
    return {o.attributes.itemByName("Tracetium", "board").value: o for o in design.rootComponent.occurrences.list}


sample = WORK / "sample"
subprocess.run([PROGRAM, "--write-sample", str(sample)], check=True, stdout=subprocess.DEVNULL)
ASSEMBLY, OTHER = sample / "Pair.TrMbd", sample / "other.kicad_pcb"
ONE = 1000000000


def write_board(width_mm):
    OTHER.write_text(
        """(kicad_pcb (version 20221018) (generator pcbnew) (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user)) (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start 0 0) (end {} 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts")))
""".format(width_mm),
        encoding="utf-8",
    )


def write_assembly(second_x_mm, count=2):
    """MB1 at the origin, MB2 turned by 90 degrees about Z and moved along X."""
    entries = [
        ("1", "MB1", "Demo.PrjPcb", "Demo.PcbDoc", 0, [[ONE, 0, 0], [0, ONE, 0], [0, 0, ONE]]),
        ("2", "MB2", "other.kicad_pro", OTHER.name, second_x_mm, [[0, -ONE, 0], [ONE, 0, 0], [0, 0, ONE]]),
    ]
    boards = [
        {
            "id": "brd_" + digit * 32,
            "designator": name,
            "project": project,
            "board": board,
            "transform": {"origin": [x * 100000000, 0, 0], "rotation": rotation},
            "side_up": "top",
        }
        for digit, name, project, board, x, rotation in entries[:count]
    ]
    doc = {"format": "tracetium-assembly", "version": 1, "id": "asm_" + "a" * 32, "name": "Pair"}
    doc.update(boards=boards, connectors=[], connections=[])
    ASSEMBLY.write_text(json.dumps(doc, indent=2), encoding="utf-8")


(sample / "other.kicad_pro").write_text("{}\n", encoding="utf-8")
write_board(40)
write_assembly(100)
imports = app.importManager.log

# started together with Fusion and stopped before it is there: not a word
addin.run(None)
app.documentActivated.fire()
assert addin.link.thread.is_alive() and not panel.controls.known
addin.stop(None)
assert not events and not app.startupCompleted.handlers and not ui.said, ui.said

# started together with Fusion: the buttons come when Fusion is there
addin.run(None)
assert addin.link.thread.is_alive() and not panel.controls.known and not ui.said, ui.said
app.isStartupComplete = True
app.startupCompleted.fire()
assert len(panel.controls.known) == 3 and not ui.said, ui.said
press("TracetiumUpdateBoards")
assert "no Tracetium boards yet" in ui.said.pop()

# linked: the program is asked for once, both boards stand where the assembly has them
press("TracetiumLinkBoards", PROGRAM, str(ASSEMBLY))
wait(lambda: len(boards()) == 2 and len(imports) == 2)
assert sorted(imports) == ["board_MB1.step", "board_MB2.step"]
assert boards()["MB1"].transform2.numbers == [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
assert boards()["MB2"].transform2.numbers == [0, -1, 0, 10, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
first = boards()

# moved: the same occurrence at another place, nothing is imported again
write_assembly(250)
wait(lambda: boards()["MB2"].transform2.numbers[3] == 25)
assert (len(imports), design.snapshots.taken) == (2, 1)
assert boards() == first

# another outline: only that board, its old shape is gone; while a command runs nothing changes
ui.activeCommand = "Extrude"
write_board(55)
time.sleep(2)
events[addin.EVENT].fire()
assert len(imports) == 2
ui.activeCommand = "SelectCommand"
wait(lambda: len(imports) == 3)
assert imports[-1] == "board_MB2.step"
assert boards() == first
assert first["MB2"].component.occurrences.count == 1

# saved while another workspace is in front: taken when the design is back
app.activeProduct = None
write_board(56)
time.sleep(2)
events[addin.EVENT].fire()
app.activeProduct = design
wait(lambda: len(imports) == 4)

# saved while the first snapshot after Update runs, by a board file the add-in does not watch yet
real = core.take_snapshot


def saved_meanwhile(*args):
    snapshot = real(*args)
    core.take_snapshot = real
    write_board(57)
    return snapshot


core.take_snapshot = saved_meanwhile
press("TracetiumUpdateBoards")
wait(lambda: len(imports) == 5)
assert "57." in first["MB2"].component.occurrences.item(0).text

# a board that cannot be read stays and is named, the other one is still followed
good = OTHER.read_text(encoding="utf-8")
OTHER.write_text("(kicad_pcb", encoding="utf-8")
wait(lambda: ui.said)
assert "Board MB2: " in ui.said.pop()
assert boards() == first
OTHER.write_text(good, encoding="utf-8")
time.sleep(1)
imports.clear()
imports.extend(["earlier"] * 3)

# a file that cannot be read is reported once and the boards stay; the next good save is taken
ASSEMBLY.write_text("{", encoding="utf-8")
wait(lambda: ui.said)
assert "Pair.TrMbd" in ui.said.pop(), ui.said
assert boards() == first
write_assembly(250, count=1)
wait(lambda: len(boards()) == 1)
assert (list(boards()), len(imports), ui.said) == (["MB1"], 3, [])

# a failed import is reported and the old shape stays
write_assembly(250)
wait(lambda: len(imports) == 4)
app.importManager.works = False
write_board(60)
wait(lambda: ui.said)
assert "could not import board_MB2.step" in ui.said.pop()
assert boards()["MB2"].component.occurrences.count == 1
app.importManager.works = True
press("TracetiumUpdateBoards")
wait(lambda: len(imports) == 6)
assert boards()["MB2"].component.occurrences.count == 1

# unlinked: the boards stay and nothing follows any more
press("TracetiumUnlinkBoards")
write_board(70)
time.sleep(1)
assert (len(imports), len(boards())) == (6, 2)

addin.stop(None)
assert not events and not panel.controls.known and not ui.commandDefinitions.known
assert not app.documentActivated.handlers

# switched on in a running Fusion: a linked design is followed at once
design.rootComponent.attributes.add("Tracetium", "project", str(ASSEMBLY))
addin.run(None)
assert len(panel.controls.known) == 3
wait(lambda: len(imports) == 7)
addin.stop(None)
assert not events and not panel.controls.known and not app.startupCompleted.handlers
assert not ui.said, ui.said
assert not list(pathlib.Path(tempfile.gettempdir()).glob("tracetium-link-*")), "temporary folders are left"
print("fusion add-in: ok")
