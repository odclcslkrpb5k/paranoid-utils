# Dependencies

The rule is to build from scratch. A package from outside the paranoid family is a review finding until it is
justified here (TC-7).

## In the programs

None.

## In tests only

| Crate | Version | Used by | Why | Instead |
| --- | --- | --- | --- | --- |
| `proptest` | =1.12.0 | every parser's tests | Property tests (TS-16): makes random input and cuts a failing one down to the smallest. The same pin and features as in the whole paranoid family. Never linked into a program. | A generator of our own has no shrinking, so its failures are hard to read |

Python's `json` module, in the build image, judges our JSON: a second reading of the format that shares no code and no
author with ours. It is not shipped.
