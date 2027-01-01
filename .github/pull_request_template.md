## What and why

<!-- One or two sentences for the person using the app. Add the CHANGELOG line under ## Unreleased. -->

## Feel

openComposer should feel quick and modern in the app and in browser mode over a real network. For a change a person sees, tick what holds, and say why where one doesn't apply.

- [ ] **Answers at once.** Every click, key press and hover shows a response within a frame. Nothing over 100 ms leaves the window frozen; it shows progress in place, not a spinner over everything.
- [ ] **Live, not polling.** Live state follows pushed events (`useFollow`); no new `setInterval` or timed re-read in `ui/src` (CI checks).
- [ ] **No layout shift.** Space is kept for what's loading, rows keep their height, and a panel doesn't jump when its data lands.
- [ ] **Motion from the tokens.** Durations and curves come from `ui/src/styles/motion.css`. Only opacity and transform move, and it reads well with reduced motion.
- [ ] **Crisp.** Focus rings show on keyboard focus, 1 px borders, numbers in tables use tabular figures, and nothing flashes empty or unstyled.
- [ ] **Keyboard first.** Arrows move through trees, lists and menus. Enter acts, Esc backs out, and Tab goes where you'd expect.
- [ ] **Keeps your place.** Going back to a page keeps its scroll and selection.
- [ ] **Quick over the network.** Checked against the perf job's numbers (75 ms round trip) on this PR; one round trip per page where it can be.

## Shown

<!-- The perf job's run for this PR has a recording of the app in browser mode (the `perf` artifact). Link it, or add screenshots. -->
