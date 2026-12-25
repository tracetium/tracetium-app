**Known errors, please keep a copy of your files** (the fixes are on their way):
- Texts at (0, 0): on a `.PcbDoc` board that held no text when Tracetium added its first one (above all boards created in Tracetium), the original editor of this format shows all those texts at (0, 0) instead of at their place. Saving the board there loses the positions for good. KiCad boards are not affected.
- Pads with the hole beside the middle: on a `.PcbDoc` board with such a pad, its copper, solder mask and paste are at the wrong place in the fabrication files. Do not send such a board to production.
- Texts on copper layers: the Clearance check and polygon pours ignore them, so such a text can touch copper of a net without a message. Check these texts by eye before you make fabrication files.
- Minimum Clearance of a rule: a new value does not change pairs of objects that have their own value in the rule (for example track to via), so a smaller gap can stay and pass the check. Set these pairs in the rule as well; the rules window shows how many differ.
- Pictures copied to another sheet: the picture is lost when the schematic is saved. Place the picture on the other sheet anew instead of copying it.
- Texts copied to another sheet: the copy can get another font or size. Check the texts after you paste them.
- Texts with the character `|` on a schematic: after saving and opening again, the text ends before that character. Do not use `|` in texts.
- Fonts in a symbol library: a changed font of a text is not saved.
- Pasted keep-outs: a keep-out that is copied and pasted on a copper layer becomes plain copper and can make a short circuit. Place a new keep-out instead of a copy.
