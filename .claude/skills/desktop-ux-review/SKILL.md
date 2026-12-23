---
name: desktop-ux-review
description: Use before building or after changing any user-reachable window, menu, panel, document tab or command in Tracetium (desktop EDA, egui) - checks that a new user finds and finishes the task without the manual, and turns findings into fixes and ui-script steps.
---

# Desktop UX review (Tracetium)

Goal: every function a user can reach is **findable, understandable and finishable without the manual** by an
engineer who knows other EDA tools but not ours. Run it twice: at design (before code) and before the commit
(on the real installed app or its ui-script screenshots).

## 1. Walk the task as a new user
Write the task in the user's words ("make an assembly of two boards and connect them"). Start from the Start page /
File menu with nothing open, never from a direct command. For each step note: where the user looks first, what they
see there, what they click. A step where the user must already know the path is a **finding**.

## 2. Discoverability gates (G27 in docs/CODE_GUIDELINES.md – each is a blocker)
- D1 Every action is a button or menu item. A sentence telling the user where to go ("use Assembly > X") is never
  the only way.
- D2 Every empty state carries the button that fills it (empty table -> "+ Add ...").
- D3 Every own document type has File > New > <type>… and File > Open <type>…; the Start page lists it.
- D4 A menu that depends on the active document stays listed; its items are disabled with a hover text saying why
  and what to do ("Open or create an assembly first").
- D5 Rows, tree nodes and canvas objects have a right-click menu with their actions; double-click does the obvious
  thing (open, edit).
- D6 Drag and drop does what the drop target suggests (a project dropped on an assembly = add it).
- D7 A multi-step flow shows its steps and the next one (step strip, highlighted next button).
- D8 Familiar EDA conventions win over invention: menu names, shortcuts and modifiers behave as engineers expect
  from the common tools (e.g. Ctrl+drag = move without wires). A deliberate difference is named in the hover text.

## 3. Heuristic pass (the ten classic usability heuristics; signifiers, feedback, mapping)
For the changed screens check and cite the heuristic per finding:
visibility of system state (progress, modified `*`, what is selected); match with the user's world (EDA words, not
code names); user control (Undo, Esc, Cancel on every dialog); consistency (same action = same name, place,
shortcut everywhere); error prevention (disable instead of fail; confirm only destructive steps); recognition over
recall (lists and pickers, not typed paths alone); flexibility (shortcuts and context menus next to menus); minimal
design (primary action emphasised, one per area); error messages say what happened and what to do; help in place
(hover texts, empty-state hints with buttons).

## 4. States and feedback
Each control has its states designed: normal, hover, pressed, focused, disabled (with reason), loading, error,
empty. Anything over ~1 s shows progress and stays cancellable; over ~10 s runs on a worker thread. Every action
gives visible feedback in the place the user looks (not only in Messages).

## 5. Output
A table: `# | finding | heuristic / gate | severity (blocker / major / minor) | fix`. Blockers (all D-gates) are
fixed before the commit. Each fix gets a ui-script step in BOTH install_test.sh and install_test.ps1 that walks the
path a new user takes (Start page / File menu -> ... -> done), plus a screenshot step where the look matters.
Record minor findings as queue rows.

## Anti-patterns seen in this repo (do not repeat)
- Feature reachable only via New > Project… > type X (MBA, 0.8.83).
- Menu that appears only when its document is active (Assembly menu).
- Empty table with a text hint instead of a button ("No boards yet - use Add Board Project…").
- Ctrl+click as the only way to multi-select; no checkboxes or "Connect with…".
