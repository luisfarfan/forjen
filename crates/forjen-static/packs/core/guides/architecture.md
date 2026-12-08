# Architecture: boundaries that hold

An architecture is the set of dependencies you refuse to have. Everything else is detail that can
change. Decide the refusals early, write them down where a tool can check them, and let the rest grow.

1. **Find the direction first.** Name the layers or modules of the project and which may know which.
   Business rules know nothing of the web framework, the database driver or the queue; those know the
   rules. If you cannot say the direction in one sentence, there is none yet: write that sentence
   before writing code.
2. **Declare it.** Name the parts under `[[boundaries.component]]` in `forjen.toml` and say what each
   may not import under `[[boundaries.forbidden]]`. From then on a change that crosses the line is a
   finding (`layer`) with the import that crossed it. A rule that lives only in a document is a wish.
3. **No cycles.** Two modules that import each other are one module with two names: neither can be
   understood, tested or replaced alone. `forjen verify` reports a cycle a change creates (`new-cycle`).
   Break it by moving what both need into a third module they both depend on, or by inverting one
   dependency behind an interface the lower module owns.
4. **Depend on what changes less.** A module that many depend on must change rarely: keep it small and
   abstract. A module that changes often should have few dependents. When a stable module needs
   something from a volatile one, the stable one declares the interface and the volatile one implements it.
5. **One reason to change per module.** If two people with different jobs would ask for changes to the
   same file, it holds two things. Size limits (`file_code_lines`, `class_methods`) are the alarm; the
   fix is to split by reason to change, not by line count.
6. **Keep the edges thin.** Handlers, controllers, commands and jobs translate between the outside
   world and the rules: parse, call, format. Logic found in an edge is logic that cannot be tested
   without the outside world.
7. **Data crosses boundaries, objects do not.** What goes from one module to another is a plain value
   whose shape the receiving side declares. Passing a framework object or a database row across is a
   dependency that the import graph does not show.
8. **Decide in the open.** A boundary changed, or an exception to one, is a decision with an owner and
   a reason (`[[policy_change]]`, `[[exception]]`), made in its own change. Record the decisions that
   are expensive to reverse in a short decision record next to the code.

In a project with debt, do not redraw everything: declare the boundaries the code already respects,
let `forjen` hold them, and add the next one when a change makes it cheap.
