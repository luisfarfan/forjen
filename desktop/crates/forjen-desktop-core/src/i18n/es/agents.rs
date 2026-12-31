//! Agents.

pub const TEXTS: &[(&str, &str)] = &[
    (
        "What did {org}'s AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.",
        "¿Qué hicieron los agentes de IA de {org}? Sus sesiones, modelos, tokens y errores de herramientas, y las ejecuciones que pidió cada uno.",
    ),
    (
        "What did the AI agents do? Their sessions, models, tokens and tool errors, and the runs each asked for.",
        "¿Qué hicieron los agentes de IA? Sus sesiones, modelos, tokens y errores de herramientas, y las ejecuciones que pidió cada uno.",
    ),
    ("Runs per requester (history of this machine)", "Ejecuciones por solicitante (historial de esta máquina)"),
    ("No agent session read for this scope", "No se leyó ninguna sesión de agente aquí"),
    (
        "Sessions, models and tokens are unknown here, not zero. `forjen lab ingest` records them; then read again.",
        "Aquí las sesiones, los modelos y los tokens se desconocen, no son cero. `forjen lab ingest` los registra; después vuelve a leer.",
    ),
    ("Sessions with a transcript", "Sesiones con transcripción"),
    ("{days} days · {n} more known only from skill logs", "{days} días · {n} más conocidas solo por los registros de skills"),
    ("{days} days read", "{days} días leídos"),
    ("Tokens, without cache reads", "Tokens, sin lecturas de caché"),
    (
        "input {input} · output {output} · cache writes {write} · plus {read} cache reads",
        "entrada {input} · salida {output} · escrituras de caché {write} · más {read} lecturas de caché",
    ),
    ("Verifications asked", "Verificaciones pedidas"),
    (
        "by these sessions · {n} runs on this machine, every organization",
        "por estas sesiones · {n} ejecuciones en esta máquina, de todas las organizaciones",
    ),
    ("Tool errors", "Errores de herramientas"),
    ("reported by the agents' own logs", "según los registros de los propios agentes"),
    (
        "{rate} per session with a transcript · from the agents' own logs",
        "{rate} por sesión con transcripción · según los registros de los propios agentes",
    ),
    ("Models", "Modelos"),
    (
        "A session's parent or children are not in the lab's report: no session is drawn under another. A run several sessions waited on is not charged to any one of them.",
        "El informe del laboratorio no dice qué sesión nació de cuál: ninguna se dibuja debajo de otra. Una ejecución que esperaron varias sesiones no se le carga a ninguna.",
    ),
    ("Sources read: {list}", "Fuentes leídas: {list}"),
    ("None used in the period.", "Ninguno usado en el período."),
    ("{n} session", "{n} sesión"),
    ("{n} sessions", "{n} sesiones"),
    ("used {n} time", "usado {n} vez"),
    ("used {n} times", "usado {n} veces"),
    ("{n} tokens without cache reads", "{n} tokens sin lecturas de caché"),
    ("{n} ended interrupted or failing", "{n} terminaron interrumpidas o fallando"),
    ("{n} more used, fewer sessions each.", "{n} más usados, con menos sesiones cada uno."),
    ("{n} available but not used in the period: {names}.", "{n} disponibles sin usar en el período: {names}."),
    ("The local history is not read yet.", "Todavía no se leyó el historial local."),
    (
        "Over the {n} runs read from this machine's history, every organization. Tokens are not in the run history. Running time is summed over runs that may overlap: it is not elapsed time.",
        "Sobre las {n} ejecuciones leídas del historial de esta máquina, de todas las organizaciones. El historial no tiene los tokens. El tiempo en marcha suma ejecuciones que pueden solaparse: no es tiempo transcurrido.",
    ),
    ("requester not recorded", "no se registró quién la pidió"),
    (
        "{runs} runs · {failed} failed · {machine} machine failures · {time} running, summed",
        "{runs} ejecuciones · {failed} con fallo · {machine} fallas de la máquina · {time} en marcha, sumado",
    ),
];
