# Spanish words of FORJEN Desktop

Latin American Spanish, plain and short, with "tú". One word for one thing, every time. The texts are in
`crates/forjen-desktop-core/src/i18n/es/`; the English in the code is the key.

| English | Spanish |
| --- | --- |
| run | ejecución |
| check | comprobación |
| Checks (step of a change) | Revisión |
| gate (planner, quality) | control |
| failed / passed | falló / pasó |
| machine | máquina |
| queue | cola |
| repository | repositorio |
| branch | rama |
| commit, pull request, rebase | commit, pull request, rebase |
| merged | fusionado; integrado when said of changes that landed |
| released | publicado |
| change | cambio |
| session / agent / helper | sesión / agente / ayudante |
| working tree, checkout | copia de trabajo, copia |
| pack / fleet / harness | paquete / flota / arnés |
| skill, suite, stack, token | skill, suite, stack, token |
| verification | verificación |
| lab | laboratorio |
| brief (what an agent is asked to do) | encargo |
| test case (of a skill) | caso de prueba |
| limit of calls (what an evaluation may cost) | tope de llamadas |
| log | registro |
| app | app |
| Settings | Configuración |
| Read again | Volver a leer |
| Overview / Setup / Standard | Resumen / Preparación / Estándar |
| Proven | probado |
| Behind / Moved (a repository) | atrasado / movido |
| quality gate | control de calidad |
| experiment | experimento |
| Where time goes (never "bottlenecks" on a screen) | En qué se va el tiempo |
| wait for a turn (not "queue") | esperar turno |
| usual / slow runs (not p50 / p95) | lo habitual / las lentas |
| Slow / Runs very often / Fails often / Unreliable / Repeated (a check) | Lenta / Muy frecuente / Falla mucho / Poco fiable / Repetida |
| "{n} of {all} failed" | "Fallaron {n} de {all}" |
| baseline / candidate | base / propuesta |

Never translated: what FORJEN prints (reasons, rule and check names, log lines), commands, paths, branch
names, JSON keys and element ids.

## Writing a text

- `tr("…")` for fixed words, `trf!("… {name} …", name = value)` for a sentence with values, `trn(n, "{n} x",
  "{n} xs")` for a count, `later("…")` for a constant translated where it is shown.
- Write the English literally in the call: the test reads the source for it.
- A count inside a sentence with several values is worded to read well for one and many ("{n} con fallo").
