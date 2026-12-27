# Skin: Nokia 2700 classic (RM-561), Onyx Black

`rm561.svg` is the front of the phone and the only source of the skin's
geometry and artwork. This file says how to read it.

```sh
rsvg-convert -z 2 rm561.svg -o idle.png                               # idle sheet
sed 's/ opacity="0"//g' rm561.svg | rsvg-convert -z 2 -o pressed.png  # pressed sheet
resvg --query-all rm561.svg                                           # id,x,y,w,h of every id below
```

## Skin package

`android/build.sh` renders the SVG into four files in `assets/skin/` of the
APK; `SkinView.java` loads them. They are build output, not in git.

| file | content |
|---|---|
| `idle.png` | The whole front, 2 pixels per unit. |
| `pressed.png` | The same with every key lit. |
| `glare.png` | Only `screen_glare`, cropped to its area. Drawn over the LCD. |
| `areas.csv` | Output of `resvg --query-all`: one `id,x,y,w,h` line per id, in viewBox units. |

The app has a second face without a skin, a large screen and keypad drawn by
`MainActivity.java`. Holding the end key changes from one to the other.

The app needs `body` (its size is the size of the front, so it must fill the
viewBox from 0,0), `screen`, `screen_glare` and the `key_*` areas. It maps
the key ids to the emulator's keys, and ignores ids it does not know.

`areas.csv` holds the bounding box of a whole group, so the artwork of a key
must stay inside its touch region. Otherwise the region in the app grows.

## Geometry

- `viewBox="0 0 460 1092"`, portrait. 10 units are 1 mm on the real phone
  (46 × 109.2 mm). Scale uniformly to fit, centre, pad with black.
- No element with an id has a transform on it or above it, except `nokia`:
  every `x`/`y`/`width`/`height` is already in viewBox units.
- The corners outside `body` are transparent.

## Elements

| id | what it is |
|---|---|
| `body` | Shell: side wall, chrome, glossy face panel, matte keypad panel. Fills the viewBox. |
| `screen` | LCD window, a plain `<rect>`, 324 × 432 (3:4). |
| `earpiece` | Speaker slot with mesh dots. |
| `nokia` | Logotype, a `<text>` stretched 1.38× horizontally. |
| `screen_glare`, `body_shine` | Decorative reflections; safe to drop. |
| `key_soft_left`, `key_soft_right` | Selection keys (white dashes). |
| `key_call` | Send key, green handset. |
| `key_end` | End/power key, red handset. The emulator has no such key yet: draw it, do not send it. Holding it changes the face of the app. |
| `key_dpad` | The scroll key artwork (chrome ring and centre key). Not a touch region itself. |
| `key_up`, `key_down`, `key_left`, `key_right`, `key_centre` | The five touch regions of the scroll key, nested in `key_dpad`. |
| `key_1` … `key_9`, `key_0`, `key_star`, `key_hash` | Numeric block, rows 1 2 3 / 4 5 6 / 7 8 9 / * 0 #. |

## Touch regions

The touch region of a key is **the first child `<rect>` of its group**
(every `key_*` except `key_dpad`). The regions do not overlap. They are
larger than the legends on purpose:

- the 12 numeric keys tile the whole keypad panel, 3 × 4;
- the direction keys reach past the chrome ring, `key_up` as far as the
  lower edge of the LCD window.

A touch that lands between two regions or just outside the outer ones
should go to the nearest region.

## LCD

Draw the emulator's 240 × 320 frame into the `screen` rect. The rect has the
same 3:4 aspect, so the frame is never distorted (1 LCD pixel = 1.35 units).
`screen` is filled with the colour of the unlit panel, shown before the first
frame arrives.

`screen_glare` sits above `screen` in the file, so on the idle sheet the LCD
covers it. To keep the reflection over live content, render it alone
(`resvg -z 2 --export-id screen_glare rm561.svg glare.png`) and draw it into
the `screen_glare` area after the frame.

## Pressed state

The keypad of the 2700 classic is one membrane: keys do not travel visibly,
so nothing is translated. A pressed key lights up instead.

Each touch-region rect is also the pressed look of its key, painted with
`opacity="0"`. Removing that attribute everywhere gives the pressed sheet
(second command above; keep the leading space in the pattern, it protects
`stop-opacity`). While a key is held, draw the pressed sheet clipped to the
key's touch region, over the idle sheet.

The sheet, not the region, decides what lights up: tiles are clipped to their
panel at the rounded corners, and a direction key darkens only its side of
the chrome ring.

| key | pressed look |
|---|---|
| Numeric, selection, send, end, `key_centre` | Backlight tile `#cfe4ff` at 22 %, 12-unit corners. |
| `key_up`, `key_down`, `key_left`, `key_right` | Shadow `#05070a` at 50 % on the ring. |

## Colours and materials

| part | finish | colour |
|---|---|---|
| Side wall | Charcoal plastic | `#17181b` |
| Trim ring, band above the keypad, scroll-key ring | Chrome | gradient `#f8fafb` … `#7b8189` (`#chrome`) |
| Face panel (earpiece, LCD window, navigation keys) | Glossy black | `#0b0c0e` |
| Keypad panel | Matte charcoal | `#1c1e22`, ridges `#08090a` |
| Unlit LCD | | `#0a0e13` |
| Logotype | Silver print | `#c9ced6` |
| Keypad and selection-key legends | Backlit, white-blue | `#dbe6f5` |
| Send legend | Backlit green | `#35d44f` |
| End legend | Backlit red | `#ff3b3b` |
| Pressed backlight | White-blue | `#cfe4ff` |

Gradients are used for the chrome and the screen glare only.

## Fonts

Legends and logotype are live text in Liberation Sans, falling back to Arimo,
Arial and Helvetica. The four share the same metrics, so the layout holds on
any machine that has one of them. Render the sheets at build time; do not
depend on fonts on the device.

## Provenance

Drawn from scratch for nemu from the proportions of the real phone
(GPL-3.0-or-later, like the rest of the repository). It contains no traced
or embedded third-party artwork; the logotype is plain text.
