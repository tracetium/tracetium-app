**Known errors, please keep a copy of your files** (the fixes are on their way):
- Texts at (0, 0): on a `.PcbDoc` board that held no text when Tracetium added its first one (above all boards created in Tracetium), the original editor of this format shows all those texts at (0, 0) instead of at their place. Saving the board there loses the positions for good. KiCad boards are not affected.
- Parts with hidden supply pins: the net name of these pins is not read, so after Update PCB their pads are on the board without a net, and no message says so. Check the supply pads of such parts by hand before you make fabrication files.
- Pads with the hole beside the middle: on a `.PcbDoc` board with such a pad, its copper, solder mask and paste are at the wrong place in the fabrication files. Do not send such a board to production.
- Pasted keep-outs: a keep-out that is copied and pasted on a copper layer becomes plain copper and can make a short circuit. Place a new keep-out instead of a copy.
