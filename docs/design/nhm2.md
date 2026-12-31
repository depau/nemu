# Skin: 3410 Light Blue (Nokia 3410, NHM-2)

`nhm2.svg` is the front of the phone and the only source of the skin's geometry and artwork. It
follows the rules of `rm561.svg` (see `README.md`) and has the three states of `nhm5.svg`: the
commands that make them, and how they are drawn, are in `nhm5.md`. This file says what differs.

## Geometry

- `viewBox="0 0 490 1164"`, portrait. 10 units are 1 mm on the real phone (49 × 115 mm). The
  shell takes the lower 1150 units. The upper 14 are room for the power key, as on the 3310.
- `body` fills the viewBox from 0,0. Outside the shell it is transparent.
- No element with an id has a transform on it or above it, except `nokia`.
- The drawing is symmetrical: each side is the mean of both sides of the photograph.

## Elements

| id | what it is |
|---|---|
| `body` | Shell, the white face with its seam and the edge of the bowl in it, the foot of the power key. Fills the viewBox. |
| `earpiece` | Four round holes and the one below them. |
| `logo`, `nokia` | The logotype, 139 × 22, printed on the face. |
| `screen` | A plain `<rect>`, 336.6 × 262.3. |
| `screen_frame` | The face around the glass and the edge of the glass. It lies over `screen` and gives it its shape. |
| `keypad` | The artwork of all keys but the power key, with their legends. Not a touch area. |
| `key_soft_left`, `key_soft_right` | The two keys with blue strokes. |
| `key_up`, `key_down` | The two scroll keys. They are separate keys, one below the other. |
| `key_call`, `key_end` | Green and red handset. |
| `key_1` … `key_9`, `key_0`, `key_star`, `key_hash` | Rows 1 2 3 / 4 5 6 / 7 8 9 / * 0 #. |
| `key_power` | The power key on the top edge, see below. |
| `lit` | The light of the keys, hidden. |

**The digits 1 to 9 are three pieces of plastic,** one for each row, with a hump for each digit. That
is why the artwork is in `keypad`: a `key_*` group must stay inside its touch area, so it holds only
the rectangle and the pressed look.

**The power key has no function yet.** The real phone has it on the top edge and the red key besides
it. Nemu has one key for both, `end`, and that is the red one here: it ends calls and, held, switches the
phone on and off. The app ignores the area `power`, because it knows no key of that name.

## Touch areas

As on the 3310: the first `<rect>` of each group, the key with a margin of about 6 units, no overlaps, and
the outer 52 units at each side free for the hand that holds the phone.

| key | x, y, width, height | key | x, y, width, height |
|---|---|---|---|
| `power` | 137, 0, 216, 40 | `up` | 195, 618, 100, 76 |
| `soft_left` | 96, 601, 93, 79 | `soft_right` | 301, 601, 93, 79 |
| `call` | 72, 682, 107, 83 | `end` | 311, 682, 107, 83 |
| `down` | 187, 712, 116, 73 | `1` | 52, 767, 118, 79 |
| `2` | 183, 791, 124, 72 | `3` | 320, 767, 118, 79 |
| `4` | 52, 849, 118, 79 | `5` | 183, 871, 124, 72 |
| `6` | 320, 849, 118, 79 | `7` | 52, 933, 118, 77 |
| `8` | 183, 951, 124, 73 | `9` | 320, 933, 118, 77 |
| `star` | 80, 1015, 100, 69 | `0` | 187, 1031, 116, 68 |
| `hash` | 310, 1015, 100, 69 | | |

When the whole front is 876 dp high, one unit is 0.753 dp: the smallest areas are 70 × 59 dp (selection
keys) and 75 × 52 dp (star and hash), the digits 1 to 9 at least 89 × 54.

The tips where a selection key meets the upper scroll key belong to none, and neither do the
narrow parts between two digits.

## Display

Nemu draws into `screen`: 96 × 65 dots in the middle, with 7 dots free on every side. That makes
110 × 79 cells of 3.06 × 3.32 units.

- **The dots are not square.** Width to height is 0.92, about 12 : 13. Measured on "Nokia 3410 - front cover
  removed-1.jpg", where the electrodes of the switched-off glass show as a faint regular pattern: 12.76
  × 13.84 pixels of the photograph from dot to dot, which is 0.306 × 0.332 mm. The pattern ends after about 97
  columns and 66 rows (one more or less), so it is the 96 × 65 dots and not something else. The cover beside
  it has the right proportions within 0.5 %, so the photograph does not stretch them. Fairly sure.
- **From left to right** the dots are in the middle of the glass. They fill 294 of the 333 units of the window.
- **From top to bottom** they sit low. In the same photograph the lower edge of the dots, measured from
  the bumps under the keys, falls on the lower edge of the window or up to 0.9 mm below it. The real phone surely
  shows every row, so the drawing leaves 3 dots there and 7 above. This is the least certain measure of
  the drawing, about 1 mm. No free photograph shows a 3410 that is switched on.
- `screen` reaches 4 dots below the glass, because the glass has a small point in the middle of its
  lower edge that needs the ground behind it. `screen_frame` covers the rest and never a dot. Its area is
  74, 317, 342, 268.

For `models/nhm2.kdl` this means `pixel-shape 12 13` and `border 7 7`. With other values the picture is
stretched into `screen` and the dots get the wrong shape. The colour of `screen` is the ground with the light off,
`#8a9184`, as in that file.

## Three states

**Pressed.** The key gets dark, most in its middle. The shadow fades out towards the edge of the touch area,
so a digit goes dark and the row that it belongs to does not. The power key gets darker.

**Lit.** This is a guess, after the 3310: no free photograph shows it. What is known is where the lamps shine
through, in the gaps between the columns (photograph of the opened phone), and a review that says that the keys light up in the
colour of the display. So digits, letters and signs are lit yellow green, `#4b9b0d`, the outer ones a little
less, and a hint of light lies around each key. The coloured signs and the two arrows stay as they are.

## Colours and materials

| part | finish | colour |
|---|---|---|
| Shell | Light blue-grey plastic | `#98abb2`; where it turns away lighter, then darker to `#5b6c73` |
| Face | Glossy white | `#e6e4e5`, at the top edge `#b9b8bb` |
| Seam | | `#23282a` |
| Keys | Matt silver | gradient `#dfdcd9` … `#857e76` (`#silver`), light on each hump, rim `#34332a` |
| Selection keys, call, end | Print | `#1c62b8`, `#0c8f68`, `#e8481c` |
| Legends, logotype | Black print | `#121212`, `#1b1a1a` |

**Which cover.** Every 3410 whose cover the sources below show, four phones of four photographers, has this one:
light blue-grey, with a white face. A fifth, on "Mobilni stariji modeli.JPG", is silver all over. No free photograph
shows a dark one. The shell is `#98a7ae` in the photographs of Spekking, which have a neutral white, and greener in the others.

## Legends

There is no live text in the drawing. Digits and letters are outlines of Noto Sans (OFL 1.1), Bold and Medium, fitted to the
place and size of the print in the first photograph. They are stretched by at most 5 %, except
the "1" and the "3", which are 16 % narrower. The signs are drawn.

## Skin package

| field | value |
|---|---|
| `name` | `3410 Light Blue` |
| `models` | `["NHM-2"]` |
| `size` | `[490, 1164]` |
| `screen` | `[76.7, 320.5, 336.6, 262.3]` |
| `layers` | `idle`; `overlay`: `screen_frame`; `pressed`; `lit`, area `[50, 600, 390, 500]` |
| `keys` | `soft_left`, `soft_right`, `up`, `down`, `call`, `end`, `0` to `9`, `star`, `hash`, `power`, with the areas above |

## Sources

Photographs from Wikimedia Commons. They were looked at and measured; nothing of them is embedded or copied.

| on Commons | author | licence | used for |
|---|---|---|---|
| Nokia 3410.jpg, and the versions "(colour balance and clean)" and "(cutout transparent background)" | Erik Baas; the versions by Ubcule | CC BY-SA 3.0 | All proportions: straight from the front. Turned by 0.4°, and made 1.5 % narrower to fit 49 × 115 mm. Place and size of the legends. |
| Nokia 3410, Model NHM-2NX-91703.jpg | Raimond Spekking | CC BY-SA 4.0 | Colours. The places of the keys, a second time. |
| Nokia 3410, Model NHM-2NX-91705.jpg | Raimond Spekking | CC BY-SA 4.0 | The power key: black rubber, about 21 mm wide, in the middle of the top edge. |
| Nokia 3410 - front cover removed-1.jpg | Raimond Spekking | CC BY-SA 4.0 | The dots, the lamps, the width of the power key. |
| Komórka Nokia 3410 październik 2017 - 1.jpg | Koefbac | CC BY-SA 4.0 | The cover. |
| Nokia 3410 (1).jpg | Yxyv | CC BY-SA 4.0 | The cover. |

The size, 115 × 49 × 22.5 mm, is what most lists of data say; a few have 50 mm for the width. The first
photograph gives 49.8 mm for a length of 115, the photograph of the cover alone 48.9.

The second photograph is taken from below. With that taken out, the centres of the nine keys compared are within about
5 units of the drawing. The corners of the window are up to 12 units off, the logotype 8, because the
face is curved and the glass lies deeper.

The logotype is that of "Nokia wordmark.svg" on Wikimedia Commons, which has it as public domain; it is a trademark of Nokia.

## Where it leaves the real phone

- The power key stands above the shell. On the real phone it cannot be seen from the front.
- The silver of the keys and the plastic of the shell are smooth here and have a fine grain in reality.
- The print on the right is a little higher than on the left in the photograph, by about 1 %. That was taken as the camera's.

## Provenance

Drawn from scratch for nemu from the proportions of the real phone (GPL-3.0-or-later, like the rest of the
repository). The outlines of digits and letters are from Noto Sans, the logotype from Wikimedia Commons, see above;
nothing else is third-party artwork.
