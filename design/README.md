# Design files

`tokens.json` defines the colors, sizes, shadows and text styles of FerrisPass. `glossary.toml` has the words the app uses and the ones it avoids. The app icon is in [brand/icon](brand/icon/README.md). How the windows use all this is in [docs/how-it-works/interface.md](../docs/how-it-works/interface.md).

Two files are generated from `tokens.json` and checked in:

| Generated file | Read by |
|---|---|
| `src/ui/ds/tokens/generated.rs` | the app, through `cx.ds()` |
| `assets/theme/ferrispass.theme.json` | GPUI Kit, one theme per mode |

There is no build script. A test generates both files again and compares them byte for byte with the checked-in ones, so `cargo test` fails if you change `tokens.json` and forget to update them.

## Changing a value

1. Edit `tokens.json`. A color is written once, as a primitive, and tokens point at primitives or at other tokens. Only colors with transparency are written elsewhere: as hex, `#RRGGBBAA`, such as `scrim` and the shadows, or as a token with an `alpha`.
2. Run `FP_UPDATE_GOLDEN=1 cargo test golden` to write the generated files.
3. Run `cargo test`. It checks the contrast of every pair under `contrast` in all four modes. The numbers under `documented` are the exact ratios, to two decimals. If one no longer matches, check that the color is what you want and then change the number.
4. Commit `tokens.json` and the generated files together.

## What is in tokens.json

- `primitives` are the raw colors. A name is the color family and the OKLCH lightness times 1000, so `sand.974` has a lightness of 0.974. Each has its hex value, which the app uses, and its OKLCH coordinates. A test checks that both describe the same color. For a new step, move the lightness and keep chroma and hue. If the color leaves sRGB, lower the chroma. Then enter the hex value.
- `semantic` has the colors the interface code reads, for the modes `light`, `dark`, `light-hc` and `dark-hc`. The last two are for "Increase contrast" in macOS. A token without a value for them uses the one from `light` or `dark`.
- `aliases` are fixed names for one use, `brand` has colors for drawings only, and `components` has the colors of components that differ from `semantic`.
- `elevation`, `dimensions` and `typography` are shadows, sizes in points at text size 13, and text styles. The text styles are also written out in `src/ui/ds/typography.rs`, and a test compares the two.
- `contrast`, `exempt`, `neutral_family` and `hue_separation` are the rules for colors that `src/ui/ds/tokens/contrast.rs` tests. A pair that misses its minimum needs an entry with a reason in `exempt`. A test there also counts these entries, so change its number too.
- `kit` maps the tokens to the color keys of GPUI Kit.
- `css_aliases` has names for use in CSS. Nothing in the app reads them.

## The GPUI Kit theme

The theme file sets every color key the Kit knows, in all four modes, so that none of the Kit's own colors appear. Two of the keys are easy to misread. `accent` is the Kit's hover color in menus and lists; copper is `primary`. `switch.background` is the track of a switch that is off. The Kit paints a switch that is on in `primary`, and in FerrisPass such a switch is never copper, so give a Kit switch the color `switch.on.bg` where you use it.

The file has no `font.size`. The Kit would apply it with every change of theme and overwrite the text size the user has chosen, so FerrisPass sets the size after each change.

## Fonts

The interface uses `.SystemUIFont`, the name under which GPUI finds the macOS system font.

Passwords, one-time codes and other text where similar letters matter are set in Atkinson Hyperlegible Mono. The app includes the two weights it uses as static files, because GPUI gets only one weight out of the variable font. They are unchanged copies from `fonts/ttf/` in [googlefonts/atkinson-hyperlegible-next-mono](https://github.com/googlefonts/atkinson-hyperlegible-next-mono) at commit `154d50362016cc3e873eb21d242cd0772384c8f9`:

| File in `assets/fonts/` | Git blob |
|---|---|
| `AtkinsonHyperlegibleMono-Regular.ttf` | `a55ce8b42877d04efc0d3b85b2477c06217f0f44` |
| `AtkinsonHyperlegibleMono-Medium.ttf` | `9fe029edc20dcef55c0416a7a08025197aaaf11f` |

`git hash-object` prints the blob hash of a file, so you can compare a copy with that repository. The license is in `assets/licenses/OFL-AtkinsonHyperlegibleMono.txt`; it names no Reserved Font Name.

To update the font, take both files and `OFL.txt` from the same commit, do not convert or subset them, and change the commit and the blob hashes above.

If the font does not load, FerrisPass says so on stderr at startup and uses Menlo.
