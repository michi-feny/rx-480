# RX 5700 XT (RDNA1) work on the VIctory port

This repository is a **handover**, not a fork we maintain in the open. It exists so the patch
series described below can be read as 37 separate commits instead of one large diff.

## Branches

| Branch | What it is |
|---|---|
| `main` | this page only |
| `serie35` | 37 patches on top of **v0.3.5**, one commit each |

`serie35` = `e5cfb33`, 40 commits total: the imported v0.3.4 and v0.3.5 sources, one normalization
commit (`02525f4`), then the 37 patch commits. Only those last 37 are ours.

## About the base commit

The v0.3.5 source we started from arrived as a Windows archive, i.e. with CRLF line endings. The
project's `.gitattributes` says `* text=auto eol=lf`, and the patch series was written against the
LF form, so the first commit normalizes line endings for the whole tree. **That commit changes no
content.** It is only there so the 37 patches apply and read cleanly.

If you want the series on your own v0.3.5 commit, rebase it:

```sh
git fetch https://github.com/michi-feny/rx-480 serie35
git rebase --onto <your-v0.3.5> 02525f4 FETCH_HEAD
```

(`02525f4` is the normalization commit; the patches themselves only touch 100 files.)

## What is in the series, honestly

- 37 patches. Most of them are instruments behind `VICTORY_*` switches, which are **off by default**.
- A smaller part fixes real defects in the port's handling of this card.
- At least one turned out to do nothing at all (see below), and a few were written for a problem
  that later turned out not to exist.

**No per-patch fps numbers are included.** We measure before we publish; we are not there yet.

## One patch to skip

`N21 STROM` (the first commit) does nothing on this card: during loading it is called 28,139 times,
builds nothing (`grund=kopf-passt-nicht`), and writes a stderr line on every call — about 28,000
lines in one load. It is the reason a load can spend seconds just writing to stderr.

## Commits worth reading first

| Commit | Subject | Why it may matter to you |
|---|---|---|
| `87f47f5` | Serve host texture memory from blocks made once | the RAM change: host texture and staging memory out of blocks instead of many small allocations |
| `3b524b0` | Account where submission copies go, and what limits them | turned "copies cost time" into 14.3 ms CPU compare / 3.4 ms copy / 0.0 ms card |
| `55b7f40` | Log every submission: lists, fences, wait time | the tool that shows the submitting thread standing for a minute between two submissions |
| `330d37d` | Log which texture is brought up to date, when, and why | the tool behind "1,389 slots wait for memory while the card is nearly empty" |
| `05419d9` | Explain why a recorded draw never appears in the frame | drops by cause, with the pipeline key of the ones that fall out |
| `c2bf718` | Put the copy destination's state back when the copy is refused | the only one of our switches that runs in our measurement profile |
| `331b61d` | Count indirect calls that could merge into the previous one | where the per-draw tax could be reduced |

## Measured on the RX 5700 XT (our own runs)

- 212 world frames: median 146 ms = 6.8 fps; **58 % of those frames are stalls** (GPU ≥ 80 ms,
  median 189 ms), while the same draw count costs 15 ms in the frames that are not stalled.
  Clean frames 16.7 fps, stalled frames 4.2 fps.
- Same pixel count, wall view vs open world: 16 ms vs 181 ms of GPU time.
- On an 8 GB card the port's own allocations held **4,939 MB of a 7,049 MB budget** while the
  title's textures needed 1,643 MB, with 10,925 texture-level slots waiting for memory.

## Known problem we have not solved

The level does not finish loading on this card. During the loading screen the title presents at
~860 fps with 12–28 draws, while **1,389 texture slots wait for memory although VRAM usage is only
1,435 of 7,383 MB**. After about 64 s without a submission the device is lost (`0x887A0005`).

No switch set we tried changes this: 17 switches, 20 switches and 106 switches all fail the same way,
and removing our own `STROM` and `BUILD_BUDGET_MS` switches made no difference either.
