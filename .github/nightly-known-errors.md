**Known errors, please keep a copy of your files** (the fixes are on their way):
- Texts at (0, 0): on a `.PcbDoc` board that held no text when Tracetium added its first one (above all boards created in Tracetium), the original editor of this format shows all those texts at (0, 0) instead of at their place. Saving the board there loses the positions for good. KiCad boards are not affected.
- Pads with the hole beside the middle: on a `.PcbDoc` board with such a pad, its copper, solder mask and paste are at the wrong place in the fabrication files. Do not send such a board to production.
- Pasted keep-outs: a keep-out that is copied and pasted on a copper layer becomes plain copper and can make a short circuit. Place a new keep-out instead of a copy.
- Pick and Place from an OutJob: the report rounds the rotation to whole degrees, so a part at 22.5° is listed at 23°. If the board has such parts, use the Pick and Place command of the File menu or Order PCB, which write the exact angle.
