# Reviews of the standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in the Dockerfile, and
the whole change before the pin moves. One section per commit, newest first. A flaw is reported to
the standard and corrected there; the pin waits.

## a728383f56cc88fcdf2ea8ecab0b9dab1fb5ba5f

From: none
Ran: a search of all four crates' sources for what they run, write, delete and read from the environment; the
manifests. The full reading of this commit and the ones before it is Paranoid UI's (its docs/tool-reviews.md), the
same owner's, and this relies on it.
Found: nothing. They run cargo, git and grep, write under `.cache` and to the two lists they are told to `--record`, have
no `unsafe` and no network use, and depend on `rustc-demangle` alone.
