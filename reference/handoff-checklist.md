# Implementation handoff checklist

Use this checklist before an implementation lane starts from a specification.

- [ ] The specification manifest is approved or covered by a recorded user
      waiver, and its hash is recorded.
- [ ] The permission reference and counsel rule version are recorded.
- [ ] Every input fixture has an approved hash and a public or restricted
      classification.
- [ ] The fixture bytes are available through the approved clean-room path.
- [ ] No Adobe binary, installation, extracted profile, model weight, or
      restricted reference render is in the handoff.
- [ ] The specification lists stage order, input domains, tolerances, and
      failure cases.
- [ ] The specification names the tests and gate commands.
- [ ] The implementation lane has run `anix rea status --json` and recorded the
      report hash.
- [ ] The implementation lane has a written test plan for corruption,
      determinism, and requirement coverage.
- [ ] Open gaps are listed rather than filled with guesses.
