"""The part of the add-in that knows nothing about Fusion: start Tracetium, notice changes, compare snapshots.

Everything here may run on the add-in's worker thread. Standard library only. MIT OR Apache-2.0.
"""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time

POLL_SECONDS = 1.0
RETRY_SECONDS = 10.0
RUN_SECONDS = 300
CLOCK_SECONDS = 2  # file systems and file servers do not keep the time of this computer exactly
PROJECT_FILTER = (
    "Tracetium boards (*.TrMbd;*.PrjPcb;*.PcbDoc;*.kicad_pro;*.kicad_pcb)"
    ";;All files (*.*)"
)


class LinkError(Exception):
    """A sentence for the user."""


def program_places(platform=sys.platform, env=os.environ):
    """Where the installers put Tracetium, the best guess first."""
    if platform == "win32":
        roots = [env.get("LOCALAPPDATA"), env.get("ProgramFiles")]
        return [os.path.join(r, "Tracetium", "tracetium.exe") for r in roots if r]
    inside = "Applications/Tracetium.app/Contents/MacOS/tracetium"
    return ["/" + inside, os.path.join(env.get("HOME", "/"), inside)]


def find_program(stored=None):
    """The Tracetium program: the one chosen before, else an installed one, else None."""
    places = ([stored] if stored else []) + program_places()
    return next((p for p in places if os.path.isfile(p)), None)


def take_snapshot(program, project, folder):
    """Runs `tracetium --mcad-snapshot` into `folder` and returns the JSON with `folder` in it."""
    out = os.path.join(folder, "snapshot.json")
    command = [program, "--mcad-snapshot", project, "--out", out, "--models-dir", folder]
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    try:
        done = subprocess.run(
            command,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            timeout=RUN_SECONDS,
            creationflags=flags,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as e:
        raise LinkError("Tracetium could not be started: {}".format(e)) from e
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip().splitlines()
        raise LinkError(said[-1] if said else "Tracetium ended with code {}".format(done.returncode))
    if not os.path.isfile(out):
        raise LinkError("This Tracetium has no --mcad-snapshot, please update it")
    with open(out, encoding="utf-8") as f:
        snapshot = json.load(f)
    snapshot["folder"] = folder
    return snapshot


def boards_of(snapshot):
    """`{board_id: {"file", "shape", "place", "warnings"}}`: `shape` changes with the geometry, `place` with the
    placement of the board in the assembly."""
    boards = {}
    for b in snapshot["boards"]:
        name = snapshot["files"].get("board:" + b["board_id"])
        if name is None:
            continue  # see unusable_boards
        path = os.path.join(snapshot["folder"], name)
        with open(path, "rb") as f:
            shape = hashlib.sha256(f.read()).hexdigest()
        boards[b["board_id"]] = {
            "file": path,
            "shape": shape,
            "place": json.dumps(b["transform_4x4"]),
            "warnings": [w["message"] for w in b["warnings"]],
        }
    return boards


def unusable_boards(snapshot):
    """`{board_id: why}`: boards of the project that cannot be read now, or have no shape."""
    out = {
        w["board_id"]: w["message"] for w in snapshot["warnings"] if w["kind"] == "unreadable_board" and w["board_id"]
    }
    for b in snapshot["boards"]:
        if "board:" + b["board_id"] not in snapshot["files"]:
            out[b["board_id"]] = "; ".join(w["message"] for w in b["warnings"]) or "no STEP file"
    return out


def steps(have, want, keep=()):
    """What makes the boards `have` (`{board_id: {"shape", "place"}}`) the boards `want`, as (what, board_id). The
    boards `keep` stay as they are."""
    out = [("remove", i) for i in have if i not in want and i not in keep]
    for i, b in want.items():
        if i not in have:
            out.append(("add", i))
            continue
        if have[i]["shape"] != b["shape"]:
            out.append(("shape", i))
        if have[i]["place"] != b["place"]:
            out.append(("place", i))
    return out


def matrix_cm(place):
    """The 16 numbers of a placement, row by row; Fusion counts in cm, Tracetium in mm."""
    m = json.loads(place)
    return [v / 10.0 if r < 3 and c == 3 else float(v) for r, row in enumerate(m) for c, v in enumerate(row)]


def file_state(paths):
    """Size and time of every file, also of those that are not there (yet)."""
    state = []
    for p in paths:
        try:
            s = os.stat(p)
            state.append((p, s.st_size, s.st_mtime_ns))
        except OSError:
            state.append((p, None, None))
    return state


class Follower:
    """Gives a snapshot whenever a file of the linked project changed. Used from the worker thread; `follow` may be
    called from any thread, because it only replaces one attribute."""

    def __init__(self):
        self.target = None  # (program, project)
        self._seen = None  # the target and file state the last snapshot was taken from
        self._watched = []
        self._retry_at = 0.0
        self._waiting = None

    def follow(self, program, project):
        self.target = (program, project)

    def stop(self):
        self.target = None

    def again(self):
        """The next poll takes a snapshot even if no file changed."""
        self._seen = None

    def poll(self, now):
        """A snapshot (a dict) or an error (a LinkError) if there is something new, else None."""
        target = self.target
        if target is None:
            self._seen = None
            return None
        program, project = target
        if self._seen is None or self._seen[0] != target:
            self._watched, self._retry_at, self._waiting = [project], 0.0, None
        state = file_state(self._watched)
        if self._seen == (target, state) and not (self._retry_at and now >= self._retry_at):
            return None
        # a save writes for a moment: take the files when two looks in a row see the same
        if self._seen is not None and self._seen[0] == target and self._waiting != state and not self._retry_at:
            self._waiting = state
            return None
        self._waiting = None
        started = time.time() - CLOCK_SECONDS
        folder = tempfile.mkdtemp(prefix="tracetium-link-")
        try:
            snapshot = take_snapshot(program, project, folder)
        except (LinkError, OSError, ValueError) as e:
            remove_folder(folder)
            first = self._retry_at == 0.0
            self._retry_at = now + RETRY_SECONDS
            self._seen = (target, state)
            return (e if isinstance(e, LinkError) else LinkError(str(e))) if first else None
        self._retry_at = 0.0
        # a file saved during the run is seen as changed at the next look: of the files known before by their state
        # from before the run, of the others by their time
        before = {p: (size, saved) for p, size, saved in state}
        self._watched = snapshot["watched_files"]
        seen = []
        for p, size, saved in file_state(self._watched):
            if p in before:
                size, saved = before[p]
            elif saved is not None and saved >= started * 1e9:
                size, saved = None, None
            seen.append((p, size, saved))
        self._seen = (target, seen)
        snapshot["project"] = project
        return snapshot


def remove_folder(folder):
    """Deletes a folder made by `Follower`; only files, it has no folders inside."""
    try:
        for name in os.listdir(folder):
            os.remove(os.path.join(folder, name))
        os.rmdir(folder)
    except OSError:
        pass  # the system empties its temporary folder
