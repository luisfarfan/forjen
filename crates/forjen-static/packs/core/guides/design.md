# Design: code that the next change is easy in

Clean code is not a style. It is code whose next change is local: one place to read, one place to
edit, one test to write. The measures `forjen` holds are proxies for that; the principles below are
what the measures are trying to see.

1. **A function does one thing at one level.** If you have to describe it with "and", it is two. The
   alarms: `function_code_lines`, `cyclomatic` (paths to test), `cognitive` (effort to follow), `nesting`.
   Return early for the cases that end the function, name each compound condition, and move each
   branch's body into a function so that the original only decides.
2. **Few parameters, and none that switch behaviour.** Many parameters (`params`) mean the function
   knows too much, or that some of them travel together and are a value with a name. A boolean that
   selects between two behaviours is two functions.
3. **One responsibility per class or module.** Sort the methods by the fields they touch and by who
   calls them: each cluster is a type. A base class or a mixin that only moves methods elsewhere keeps
   the surface the same size.
4. **Open to extension by adding, not by editing.** When a new case means a new branch in five
   functions, the cases want to be types (or entries of a table) that each bring their own behaviour.
   Do this when the second or third case arrives, not before the first.
5. **Substitutable implementations.** Whatever implements an interface must be usable wherever the
   interface is expected, with no caller checking which one it got. A caller that asks "which kind are
   you?" is a missing method on the interface.
6. **Small interfaces, owned by who uses them.** A consumer declares the two methods it needs; it does
   not accept a type with twenty. That is what makes a fake trivial and a replacement possible.
7. **Depend on abstractions at the boundaries only.** Inside a module, call concrete code directly:
   indirection has a cost. At the edge of a module, depend on an interface the inner side owns.
8. **Say it once.** Duplicated logic (`duplication`) changes in one place and stays wrong in the
   other. Extract what is the same *knowledge*; leave alone what is merely the same text today.
9. **Names carry the design.** A name says what a thing is for, in the vocabulary of the problem. A
   name that needs a comment is the wrong name. A comment says why, never what.
10. **Errors are part of the interface.** Fail at the point where the cause is known, with a message
    that names it. Do not catch what you cannot handle, and never turn a failure into a default value.
11. **Types where a reader needs them.** Annotate the parameters of what others call (`unannotated`):
    the signature is the documentation that cannot drift.

When a measure and a principle disagree, the principle is the goal and the finding is the signal: fix
the cause it names (`forjen explain <rule>`), not the number.
