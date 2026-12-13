# Writing docs

These rules cover every page in `docs/` and `README.md`. They adapt the anix
house guide to this project. The voice is the same: direct, plain, and
instructional. The measurements come from this repo once it has ten pages, and
from anix on 2026-12-10 until then.

Ghostwriter reads the profile in `~/.config/ghostwriter/`: `soul.md` for the
voice, `docs.md` for these pages, and `readme.md` for the README. Change the
guide and the profile in the same commit. Run `avoid-ai-writing` in edit mode
after a draft.

## Where behavior goes

| Page | Carries | Never carries |
| --- | --- | --- |
| how-to: `build`, `run` | the action, the result, the stop condition | what a script or command does inside |
| explanation: `architecture` | why the boundary sits where it does | a procedure |
| reference: `reference.md` | types, flags, defaults, paths, exit codes | instructions |

`architecture.md` is the only page outside `reference.md` where internal
behavior belongs. A how-to links to it instead of explaining it.

## Budgets

| Page | Lines | Words |
| --- | --- | --- |
| `README.md` | 60 | 300 |
| a how-to: `build` | 70 | 450 |
| a runbook: `run` | 85 | 500 |
| an explanation: `architecture` | 190 | 1350 |
| `troubleshooting.md` | 115 | 660 |
| `reference.md` | generated | - |

`./scripts/check.sh` fails a page over its ceiling. `reference.md` and this page
are exempt. `roadmap.md` is exempt because it carries the requirements brief in
full. A line ceiling tracks structure and a word ceiling tracks content,
so a page with more headings and lists can grow in lines without growing in
words.

## Enforcement

`./scripts/check.sh` runs two doc gates: the budget table above, and Vale at
error level over `README.md` and `docs/*.md`.

Vale reads `.vale.ini`. Its house rules are in `styles/House/`:

- `SentenceLength` fails a page whose average sentence runs over 28 words.
- `EmDash` fails any em dash, because the voice bans them.
- `Antithesis` fails "not just X, but Y", including the split form.
- `SlopPhrases` fails the phrases listed in that file.

The word list is `styles/config/vocabularies/House/reject.txt`, and every entry
fails. `accept.txt` fixes the spelling of project names and terms, so
`Lightcraft` fails, `LightCraft` passes, and `C-41` and `C41Engine` are accepted.
Add a term to one file or the other, then rerun.

Run the gate alone:

```sh
vale --minAlertLevel=error README.md docs/*.md
```

`vale sync` fetches the Google package on first use.

## Shape

- Open with the outcome: "Builds the app and opens the simulator", not "Covers
  a first build".
- Install before the feature list. The shortest working top layer is one
  sentence, the install command, a first run, and links.
- Conditions before steps: platform, rights, disk, keys.
- A process with more than one action is a numbered or bulleted list. Number the
  items when order matters. Bullet them when it does not.
- Each item is one action, the result the reader sees, and the condition that
  stops the reader. An item that needs two actions is two items.
- One command per block. Put the platform in a comment or a heading.
- Link to the page that carries the detail instead of repeating it.
- State a limit before the command that hits it.
- One page, one job. A how-to does not list alternatives. A reference does not
  instruct.

## Prose

- Second person, imperative for steps. Present tense, active voice.
- Full sentences with articles and verbs. "Needs the SDK" becomes "You need the
  SDK".
- One idea per sentence. A sentence over 25 words with two "and"s is a candidate
  to split.
- Do not chain several actions with semicolons. Three actions in one sentence
  become three items.
- One action per step, with a visible result.
- Define a term at first use. "The engine", not "the core".
- A heading carries the message the reader sees. In troubleshooting it is the
  literal error.
- Variants get headings, not bold run-ins.
- Limits get one named section.
- Close with the next page and the condition for it.

## Project terms

- `C-41` is the app name in prose. `c-41` is the repository and the working
  directory. `C41` is the prefix in code. `LightCraft` is the upstream engine.
  Name it in legal notices, the `NOTICE` file, and repository docs, and keep it
  out of the app name, icon, and store copy.
- "The engine" is the Rust core. "The app" is the SwiftUI client.
- `simbox`, `xtool`, and `xcodegen` are lowercase in prose and code font when
  they name a command. `GitHub Actions` keeps its capitalization.
- `C41Engine` is the only Swift module that calls the engine.
- `SwiftUI`, `Metal`, `iPadOS`, and `Xcode` keep their capitalization. The
  pinned Xcode version is `27.2`; do not write `28.x`.
- "Set up" is the verb. "Setup" is the noun.

## Cut

- Rationale the command does not need.
- A step-by-step account of what a script does. It belongs in
  `architecture.md`.
- A prompt-by-prompt description of a form.
- A symptom that `troubleshooting.md` already carries.
- Branches and fallbacks the reader does not act on.
- Badges, sponsors, a table of contents, or testimonials above the build.
- The same build matrix in the README and on a docs page.

## Measured

The budget table follows the anix pages measured on 2026-12-10. Replace it with
this repo's own numbers after the first ten pages. Until then:

- Opening: one sentence, 10 to 25 words.
- Paragraph: one to four sentences.
- Step: one action, one visible result, one stop condition.
- Heading: one to five words, sentence case.
- Sentence: aim for 25 words or fewer.
- List item: one line, no trailing period on a fragment.
