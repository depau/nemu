# 2700 classic: "Certificate not on phone or SIM"

Signed games in Nokia's own content, such as Prince of Persia (Gameloft) and Tiger Woods PGA TOUR 09 (EA) in
product 0589016, 7.15, did not open in Nemu. Addresses are of the program 07.15. Same tags as in the other notes.

**Result:** the phone had no root certificates. A real phone gets them from the service program after its firmware,
out of the product profile of the package. Nemu now does the same. There is no lock to an operator.

## The message

- English text 1445 of the pack (the program counts 285 more, 0x6C2) \[H, seen on the display\].
- Opening a signed game checks the signature in its `.jad`. The result is a number; the table at 0xF11AFB2C has a text
  for each \[M\]:

| Result | Text |
|---|---|
| 1, 2, 4, 5, 13, 14 | Certificate not on phone or SIM |
| 6 | No valid certificate |
| 8, 9 | Certificate invalid according to phone's date |
| 3, 7, 10 | Invalid application |
| 15 | Unable to run application with this SIM card |

- The result in Nemu was **1** \[H, read in memory when the message came\]. 0xF0D0FC82 makes it from the answer of the
  certificate check: answer 8 gives 1 (0xF0D0FD16), answers 0x1C and 0x1D are the dates \[M\].
- SIM and network on or off, and the date 2009 or 2026, made no difference \[H\].
- 15 is the one for a game that belongs to a SIM card (0xF0D10560) \[M\]. No game here gave it.

## What was missing

- Both games are signed below "GeoTrust CA for UTI", the root of Java Verified. Their own certificates ended in 2019,
  the root in 2024; the phone does not mind for games that are installed already \[H, tried with 2026\].
- The program has ten certificates in it, but not this one, and the content has none. The store in the phone,
  `predefhiddenfolder/certificates/auth`, was empty after the first start \[H\]. That of a real phone has about 20.
- The `.dcp` of each package is a zip with `Certificates_Global_Default.xml`: 20 roots, with what each is good for. The profile
  tells the service program to write them in "Refurbish", after the files of the flash \[M\]. The file is the same in the
  six packages of the 2700 from 7.15 to 9.98 that were compared, and in one of the 5130. One of the 2730 for an
  operator has its own. Its format is in `crates/nemu-firmware/src/profile.rs`.

## In Nemu

The profile is kept with the firmware. A new phone gets the roots before its first start, and one from before when it is
off, if it has none of them. The service program sends them in messages to the phone; Nemu writes the files and the index
instead, with the records as the phone makes them when a user saves a root. The meaning of the bytes `98` in the profile
and of the first ones in a record is not known \[I: that they do not matter here\].

Files that were added without their package have no profile, so their phones still show the message. Adding the package
again is enough.
