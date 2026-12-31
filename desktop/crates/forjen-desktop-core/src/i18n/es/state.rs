//! What goes wrong while reading or sending, and the file pickers.

pub const TEXTS: &[(&str, &str)] = &[
    ("stopped: no longer in view", "detenido: ya no está a la vista"),
    ("This is my organization's harness", "Este es el arnés de mi organización"),
    ("Compare experiment", "Comparar experimento"),
    ("choose the harness folder of this organization in Settings", "elige en Configuración la carpeta del arnés de esta organización"),
    ("no repository was seen on this machine yet", "aún no se ha visto ningún repositorio en esta máquina"),
    ("FORJEN could not follow these repositories", "FORJEN no pudo seguir estos repositorios"),
    (
        "FORJEN stopped each time it was asked to follow: read again to try once more",
        "FORJEN se detuvo cada vez que se le pidió seguirlos: vuelve a leer para intentarlo otra vez",
    ),
    ("not sent: the forjen binary was not found", "no enviado: no se encontró el binario de forjen"),
    ("not sent: {why}", "no enviado: {why}"),
    (
        "the forjen binary was not found: install FORJEN, or set its path in Settings (or FORJEN_DESKTOP_BIN)",
        "no se encontró el binario de forjen: instala FORJEN o indica su ruta en Configuración (o en FORJEN_DESKTOP_BIN)",
    ),
];
