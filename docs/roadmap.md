# Roadmap to a public 1.0

Order matters more than dates. Each step is entered only with evidence from the one before.

1. **Field use on the first adopter (now).** Shadow runs beside an existing gate; every divergence
   classified as regression, known error of the old mechanism, intended improvement or limitation.
   Exit: a month of real changes with no unexplained divergence.
2. **Calibration.** Limits and remedies adjusted from that use; each surprise becomes a conformance
   case. Rust limits calibrated on more than one codebase.
3. **Second and third adopters, unrelated codebases.** What was specific to the first adopter shows up
   here. Exit: adoption without changes to the core.
4. **Reach.** Windows; Go structural analysis; reliable change coverage; local packs able to carry
   canary templates for more tools.
5. **Distribution.** Signed release assets, Homebrew and `cargo binstall`, reproducible-build
   verification, SBOM.
6. **Opening.** The repository is public. What this step asked for stays as the exit for 1.0: a security
   review by someone other than the author, the contracts frozen as `schema = 1` with a compatibility
   promise, and documentation tried by a newcomer end to end.

Not on the roadmap, on purpose: a hosted service, telemetry, a single quality score, an agent
orchestrator, a rules marketplace.
