**Known errors, please keep a copy of your files** (the fixes are on their way):
- 3D models on the bottom side, from boards saved by an older Tracetium: a part with a STEP model that stands on the bottom side at another angle than 0° or 180° has a wrongly turned model in its `.PcbDoc` file. This version writes new parts correctly but does not repair the old ones. Delete such a part and place it again; turning it is not enough.
- Pictures copied to another sheet: the picture is lost when the schematic is saved. Place the picture on the other sheet anew instead of copying it.
- Texts copied to another sheet: the copy can get another font or size. Check the texts after you paste them.
- Texts with the character `|` on a schematic: after saving and opening again, the text ends before that character. Do not use `|` in texts.
- Fonts in a symbol library: a changed font of a text is not saved.
