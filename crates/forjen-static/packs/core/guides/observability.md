# Observability: being able to answer "what happened" without guessing

A system is observable when a person who was not there can tell what it did and why, from what it
recorded. Build that in with the feature, not after the incident.

1. **Decide the questions first.** For each feature: how will we know it works, how will we know it
   is slow, how will we know it failed, and for whom? What you record follows from those questions.
2. **Three signals, three jobs.** Metrics say how much and how often (rates, errors, durations).
   Traces say where the time went across services. Logs say what exactly happened in one case. Do
   not make one do another's job.
3. **Structured, with the identifiers that join them.** Every log line and span carries the request
   or trace identifier, the tenant or account, and the operation. Fields, not sentences, so that they
   can be filtered. One event per thing that happened, at the place it happened.
4. **Levels mean something.** Error: someone must look. Warning: it worked, by a path it should not
   take. Info: a business event worth counting. Debug: off in production. An error logged and then
   swallowed is a lie in both directions.
5. **Record the decision, not only the outcome.** When code chooses (a fallback, a retry, a refusal,
   a cache hit), say which branch it took and on what input. That is what explains a result later.
6. **Never the payload.** No secrets, tokens, credentials or personal data in any signal. Identify
   records by their identifier.
7. **Distinguish whose failure it is.** A user's mistake, a bug in the code, a dependency that did not
   answer, a resource that ran out: different classes, different owners, different alerts. A single
   "failed" hides all four.
8. **Unknown is a value.** When something could not be measured or the cause could not be
   established, record that it is unknown. A plausible guess written as a fact is worse than a gap.
9. **Alert on what a person must act on,** with the symptom the user sees, not on every internal
   wobble. An alert nobody acts on trains people to ignore the next one.
10. **Verify with the signals.** After a change ships, look at them. A deploy without a look at its
    errors and latency is a hope.

`forjen` applies the same rules to what it runs: every run is recorded with who asked, on what code,
what it used and how it ended; a failure carries a class that says whose problem it is; and
`forjen runs explain <run>` lists the evidence and, apart, what is not known.
