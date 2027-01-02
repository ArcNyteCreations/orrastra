# Review checklist

For the session that reviews a pull request. You did not write this code, and you can block it. A review that finds
nothing says what was checked.

**Who.** Every pull request: a fresh Opus session. Solvers, graphics code, threading and saved files: also a second
review by Fable 5.2. Fable also reviews the core design in stages 1 and 2 and does the clean-up pass after each stage.

**How.** Read the whole change, and enough around it to judge it. Build it and run it; don't trust the description.
Post findings on the pull request, each with the line, what goes wrong and when, marked **must fix** or **suggestion**.
The author fixes them and you check the fixes.

**Verdict.** End with a comment that names the commit: "blocks at `abc1234`" or "clear at `abc1234`". A new push needs a new verdict on what changed.

**Who merges.** The Opus reviewer, and nobody else: once every review the change needs is clear at the newest commit, and the checks are green, all of them: a draft's run goes without the tests on Windows and doesn't count.

**A red main.** A ready pull request leaves some of the Linux tests to main (`build.yml`), so its full run has one skipped job, `linux-tests`.
While an issue "Main is red on Linux" is open, nothing is merged but its cure. A skipped `windows-tests` means a draft's run.

## Blocks the merge

1. **Private things.** Film scenes, bought or scanned characters, story names or pictures of them anywhere: files, tests, logs,
   build downloads, commit messages. Look at every picture and data file that is added. Check this first: it can't be taken back.
2. **It does what it says.** Try it as a person would. Look for the case the author did not mention: empty, huge,
   cancelled halfway, done twice, undone.
3. **No lost work.** Saving, crashing, running out of memory or disk, and losing the graphics card never cost the person
   their scene. Files are written whole, then swapped in.
4. **Saved scenes open.** Every scene of `tests/old-app` and of earlier releases opens with the same data. What isn't known
   stays in the file and is shown as such.
5. **Correct results.** Checked against the old app's answers, a formula or a long reference, not only against itself. A
   difference that is meant to be better is named, and the owner judges looks.
6. **The window never waits.** No file, lock, card or long loop on the window thread.
7. **Speed.** Key times are no worse than before or than the old app, measured, with how busy the card and processor were.
8. **Huge scenes.** Nothing assumes the scene fits in memory or counts in 32 bits. No work over everything where only a part changed.
9. **By hand.** Whatever AI or a script can do has a control on screen, and shows what it did.
10. **Tests earn their place.** Each protects correct results, saved scenes, crashes, speed or a real bug, and fails when the
    thing is broken. Ask for the others to be deleted. No test was loosened or skipped to get green.
11. **Nothing open is settled by accident.** Compare with the open list in DECISIONS.md, words included.
12. **Nothing old beside the new.** What was replaced is gone, with its tests. No code for later, no second way to do a thing.
13. **Licences.** Everything new is free, fits GPL-3.0-or-later, and is pinned. No code copied from Blender, though its licence would fit: read it, write ours.

## Look hard at

- **`unsafe`, Vulkan, threads:** is each `SAFETY` line true? Who frees it, and is the card done with it? What if this step
  fails? Can two threads wait on each other?
- **Saved files:** what does an older build do with it, a newer one, a damaged one?
- **Solvers:** energy, momentum and mass over time; what a big time step does; the same result twice.
- **Size:** could it be half as long? Is there a simpler design that does the same?
- **Words:** can someone who doesn't read code understand what is on screen?

Style is for `rustfmt` and `clippy`. Don't spend findings on taste.
