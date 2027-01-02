# para-calc: plan

Status: **approved by the owner, 2027-01-02,** with the four proposals of §7. Being built: §6 says how far.

A calculator in a window, without buttons: one line to type into, and the history above it.

```
+- para-calc ---------------------------------+
|  2.5 * 3.1                            7.75  |
|  sqrt(2)              ≈ 1.4142135623730950488|
|  0.1 + 0.2                             0.3  |
+---------------------------------------------+
| [ 200 + 10%                               ] |
|                                       = 220 |
+---------------------------------------------+
```

## Goals, in order

1. **Bulletproof.** Nothing typed or pasted can crash it, freeze the window or fill the memory: `9^9^9^9` included.
2. **Accurate.** Every digit shown is right. What is not exact is marked `≈`.
3. **Fast.** An ordinary answer is there as you type.

## 1. Use

- **Typing** shows the answer under the line, dimmed, while what is typed can be worked out. An error shows only after
  Enter: half a formula is no mistake.
- **Enter** puts input and answer into the history and empties the line. If it is an error, the line stays as it is, the
  reason appears below it, and the place is selected.
- **Double-clicking** an input or an answer in the history copies that text into the line at the cursor, in place of what is selected there.
- **Up and Down** in the line go through earlier inputs. A right click on a row copies either text to the clipboard,
  removes the row or clears the history.
- It follows the desktop's font, and looks like the other programs on paranoid-ui.

## 2. What it understands

| | |
|---|---|
| Numbers | `12`, `.5`, `1e-6`, `0xff`, `0b101`; `1,234.5` outside a function's parentheses |
| Operators | `+ - * / ^ !`, `%`, `mod`, parentheses; `×`, `÷`, `−`, `·` and `**` from pasted text |
| Functions | `sqrt cbrt abs round floor ceil min max`, `ln log log2 exp`, `sin cos tan asin acos atan` |
| Names | `pi`, `e`, `ans` (the last answer, with nothing rounded off) |

Where calculators differ, this one does as follows:

- `-2^2` is -4, and `2^3^2` is 2^(3^2), as in mathematics.
- `200 + 10%` is 220, as on a desk calculator. Anywhere else `10%` is 0.1.
- `log` is to base 10, and `ln` to base e.
- `2pi` and `2(3+4)` multiply. `1/2pi` can be read two ways, so it is refused with both spelled out. This eliminates the
  wrong guess; a rule in a manual would only administer it.

- Angles are in degrees, with or without `°`. `rad` stands at the end, of a formula or of what is in parentheses, and is for all of
  that: `sin(pi/6 rad)`. Where part of it is in degrees it is refused: `30° + (pi/6 rad)` is 60.
- `7 % 3` and `7 % -3` are refused, with a word on `mod`. So is `0,5`: a comma separates thousands.

Not in the first version: units, variables, functions of your own, complex numbers, graphs.

## 3. Numbers

Ordinary programs calculate with 64-bit floating point, where `0.1 + 0.2` is 0.30000000000000004. Here:

- **Fractions of whole numbers of any length** carry everything that `+ - * /` and whole powers give, so these are exact.
- **Roots, logarithms and angles** are worked out as two bounds with the true value between them. If the bounds do not yet
  agree on all the digits to be shown, it is done again with more digits.
- Multiples of pi are kept as such, so `sin(pi)` is exactly 0.
- **Shown:** an exact answer of up to 30 digits in full; otherwise 20 digits, rounded, with `≈`. Very large and very small
  answers are shown as `1.5e300`.
- A double-click copies the digits that are shown. So a copied third, times 3, is 0.99999999999999999999; `ans * 3` is 1.
- Some things can't be settled by any number of digits, such as whether `sqrt(2)*sqrt(3) - sqrt(6)` is 0. At a fixed
  limit it gives up: that answer is `≈ 0`, and dividing by it is an error that says why.

## 4. Safety

- **Limits**, each a named constant with its reason: length of the input, depth of parentheses, digits of a number, and
  work for one answer. A power or factorial is measured before it is worked out.
- **The window never waits.** Answers come from a thread of their own, and a newer input makes it drop the older one.
- **The history file** is read as if a stranger had written it: bounded, and a damaged line is left out. It is replaced
  whole, as para-convert's outputs are, so a full disk leaves the old one. Only its owner can read it.
- No confined child process, unlike para-convert: what comes in is a line of text, read by safe code of our own.

## 5. What it stands on

- **paranoid-ui**, at one commit, for window, line and clipboard. Its `List` knows rows only, so the history is a small view
  of our own. Inserting at the cursor is not possible from outside its `Entry` today: asked of paranoid-ui.
- **The first packages from outside the family in a program of this repository**, all through paranoid-ui: `x11rb`,
  `x11rb-protocol`, `rustix`, `linux-raw-sys`, `bitflags`, `gethostname`, `unicode-segmentation` and `unicode-linebreak`. To write
  them again here would be a second toolkit. `docs/dependencies.md` will name each, with the exact list from the lockfile.
- **The arithmetic is our own**, a crate without dependencies: nothing in the family has one.

## 6. Steps and proof

1. `crates/number`: whole numbers, fractions, bounds, functions. Judged against Python's `fractions` and `decimal`, which share
   no code with ours, on many random formulas; property tests; fuzzing.
2. `crates/calc`: reading formulas, and answers. Each rule in §2 is a test, and the reader is fuzzed.
3. The window: tests without a display, as paranoid-ui provides, then the real program on a virtual one, with screenshots.
4. Release: both programs in `install.sh`, and a launcher for the desktop's menu. Static as para-convert is:
   paranoid-ui's gallery at `d2f9ee3`, built that way, is one file of 7 MB and ran on a virtual display (2027-01-02).

An independent review, then CI, then `main`, as before.

Done on 2027-01-02: 1, 2 and 3, and an independent review, which found twelve faults. Eleven are mended, each with a test. Open: inserting at the cursor, and the
twelfth, pasted text of several lines, whose line ends the toolkit leaves out, so that `12` above `34` is pasted as `1234`. Both are
asked of paranoid-ui.

## 7. Settled by the owner, 2027-01-02

Each as proposed.

1. **Double-click: insert at the cursor, or replace the line?** Proposed: insert, so that old answers can be put together in a
   new formula. In an empty line both are the same.
2. **Angles: is `sin(30)` of degrees or of radians?** Proposed: degrees, as in CAD, and the answer's row says so
   (`sin(30°)`); `sin(pi/6 rad)` is for the others. There is no switch, whose forgotten position gives wrong answers.
3. **Is the history kept between runs?** Proposed: yes, the last 1,000 rows, with "Clear history" in the menu.
4. **Units, such as `3/8 in to mm`?** Proposed: not in the first version, but next.
