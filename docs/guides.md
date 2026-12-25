# Quick guides

The light bulb in the menu bar (Help › Quick Guides…) shows short guides. Their texts are data, so they can change
without a new version of the program.

- `tracetium/crates/tr-ui/assets/guides.json` is part of the program. It is shown without a network.
- <https://tracetium.com/docs/guides.json> is the same file on the web site, <https://tracetium.com/docs/guides> its
  readable page.

## What the program does
Opening the window downloads the file from the web site, once per run of the program and again after a failure. Until
it arrives, and when it cannot be used, the window shows the program's own guides. The request carries nothing about the
person, the computer or the designs. The check box "Read new guides from tracetium.com" at the end of the window
switches it off for good. With `--mcp` and in tests nothing is downloaded.

The file from the web is used when its `revision` is not lower than the one in the program. It is only shown as text: a
guide can name one of the commands listed below for its button, nothing else.

## The file
```json
{
  "format": 1,
  "revision": 1,
  "groups": [
    {"title": "Board", "guides": [
      {"title": "Check the board", "needs": "board", "steps": [
        {"text": "Checks the design rules.", "menu": ["Tools", "Design Rule Check…"]}
      ]}
    ]}
  ]
}
```

| Field | Meaning |
|---|---|
| `format` | 1. Another number means that this version cannot read the file and shows its own guides. New optional fields do not need a new number. |
| `revision` | Raise it by one with every change of the texts. |
| `title` of a guide | Different for every guide. |
| `needs` | What has to be open: `project`, `sheet`, `board` or `assembly`. Leave it out when nothing is needed. |
| `action` | The button of the guide: `open_project`, `new_project`, `new_assembly` or `assistant_guide`. |
| `menu` | The labels of the real menu items. After two spaces a label names its shortcut: `"Wire  P, W"`. |
| `from`, `until` | First and last version a guide or a step is for, such as `"0.8.320"`. |

A file is not used when it has more than 256 KB, 200 guides, 30 steps in a guide, 8 menu items in a step or 600
characters in one text.

A version of the program leaves out what it does not know: a guide with an unknown `needs`, the button of an unknown
`action`. When a command moves, keep the old step with `until` and add the new one with `from`, because people with the
older version read the same file.

## Changing a guide
1. Change `site/docs/guides.json` in the web repository, raise `revision` and run `python3 tools/make_guides.py` there.
2. Check the menu paths in the real menus:
   `TR_GUIDES_FILE=<path to guides.json> cargo test -p tr-ui --test app guides::menu_paths`
3. Merge it. The guide is live.
4. Copy the file to `tracetium/crates/tr-ui/assets/guides.json`, so the next version has it without a network too.
