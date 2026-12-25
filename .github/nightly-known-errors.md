**Known errors, please keep a copy of your files** (the fixes are on their way):
- Texts at (0, 0): on a `.PcbDoc` board that held no text when Tracetium added its first one (above all boards created in Tracetium), the original editor of this format shows all those texts at (0, 0) instead of at their place. Saving the board there loses the positions for good. KiCad boards are not affected.
- Pads with the hole beside the middle: on a `.PcbDoc` board with such a pad, its copper, solder mask and paste are at the wrong place in the fabrication files. Do not send such a board to production.
- Pictures copied to another sheet: the picture is lost when the schematic is saved. Place the picture on the other sheet anew instead of copying it.
- Texts copied to another sheet: the copy can get another font or size. Check the texts after you paste them.
- Texts with the character `|` on a schematic: after saving and opening again, the text ends before that character. Do not use `|` in texts.
- Fonts in a symbol library: a changed font of a text is not saved.
- Pasted keep-outs: a keep-out that is copied and pasted on a copper layer becomes plain copper and can make a short circuit. Place a new keep-out instead of a copy.
