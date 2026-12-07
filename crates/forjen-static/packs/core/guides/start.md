# Start: a new project, or new work in an empty area

The goal of the first hour is a project where a mistake is caught by a command, not by a reader.

1. **Look before you build.** Run `forjen check`. It reads the repository without running anything and
   reports the stacks it recognizes, the commands it found and the kinds of verification that are
   missing (`test`, `lint`, `types`, `format`).
2. **Close the gaps in this order:** a formatter (ends style arguments), a linter (catches mistakes
   cheaply), a type checker where the language has one, then the first test. Use the tools the
   ecosystem already uses; `forjen` does not replace them, it checks that they run and that they bite.
3. **Write the first test against behaviour**, through the public entry point, before the second
   feature. A project whose first test arrives late is shaped so that it is hard to test.
4. **Declare the commands.** `forjen init` writes them to `forjen.toml`. Each one is run once and then
   seen to fail on a planted mistake; only then does its "pass" count.
5. **Decide the boundaries early**, while they are free: which part is the core, which parts talk to the
   outside (database, HTTP, files). Declare them under `[boundaries]`; from then on an import in the
   wrong direction is a finding, not a review comment.
6. **Keep functions small from the start.** The limits apply to new code from the first commit: nothing
   is debt yet, so nothing is grandfathered.

Finish each piece of work with `forjen verify`. Exit code 0 is the only "done".
