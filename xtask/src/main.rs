// SPDX-License-Identifier: GPL-3.0-only

//! Tareas de desarrollo. Uso: `cargo xtask mail <orden>`.

use std::io;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use cuelebre_testkit::{BULK_USER, FIXTURES_USER, Imap};

const USAGE: &str = "\
Uso: cargo xtask mail <orden>

Órdenes:
  up             Arranca el servidor de correo de pruebas (Docker)
  down           Lo detiene y borra todos sus datos
  seed           Carga los correos de ejemplo en ana@cuelebre.test
  gen <n>        Genera n correos en carga@cuelebre.test (buzón INBOX)
  reset          down + up + seed
  status         Muestra cuántos mensajes hay en cada cuenta de pruebas
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["mail", "up"] => up(),
        ["mail", "down"] => down(),
        ["mail", "seed"] => seed(),
        ["mail", "gen", count] => match count.parse() {
            Ok(count) => generate(count),
            Err(_) => Err(io::Error::other(format!(
                "número de correos no válido: {count}"
            ))),
        },
        ["mail", "reset"] => down().and_then(|()| up()).and_then(|()| seed()),
        ["mail", "status"] => status(),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn compose(args: &[&str]) -> io::Result<()> {
    let file = cuelebre_testkit::workspace_root().join("dev/mail/docker-compose.yml");
    let status = Command::new("docker")
        .arg("compose")
        .arg("--file")
        .arg(file)
        .args(args)
        .status()
        .map_err(|err| io::Error::other(format!("no se pudo ejecutar docker: {err}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "docker compose {} falló ({status})",
            args.join(" ")
        )))
    }
}

fn up() -> io::Result<()> {
    compose(&["up", "--detach"])?;
    cuelebre_testkit::wait_until_ready(Duration::from_secs(60))?;
    println!(
        "Servidor de correo listo. IMAP en {}.",
        cuelebre_testkit::IMAP_ADDR
    );
    Ok(())
}

fn down() -> io::Result<()> {
    compose(&["down", "--volumes"])
}

fn seed() -> io::Result<()> {
    let mut imap = Imap::login(FIXTURES_USER)?;
    let existing = imap.message_count("INBOX")?;
    if existing > 0 {
        return Err(io::Error::other(format!(
            "{FIXTURES_USER} ya tiene {existing} mensajes; usa `cargo xtask mail reset`"
        )));
    }
    let paths = cuelebre_testkit::fixture_paths()?;
    for path in &paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Unos pocos mensajes llevan marcas para que haya estados variados.
        let flags = match &name[..2] {
            "01" | "04" | "05" => "\\Seen",
            "03" => "\\Seen \\Flagged",
            _ => "",
        };
        let message = cuelebre_testkit::to_crlf(&std::fs::read(path)?);
        imap.append("INBOX", flags, None, &message)?;
    }
    println!(
        "{} correos de ejemplo cargados en {FIXTURES_USER}.",
        paths.len()
    );
    Ok(())
}

fn status() -> io::Result<()> {
    for user in [FIXTURES_USER, BULK_USER] {
        let count = Imap::login(user)?.message_count("INBOX")?;
        println!("{user}: {count} mensajes en INBOX");
    }
    Ok(())
}

const PEOPLE: [(&str, &str); 8] = [
    ("Bea Castro", "bea@cuelebre.test"),
    ("Carlos Noriega", "carlos@cuelebre.test"),
    ("Diana Rey", "diana@cuelebre.test"),
    ("Emilio Sanz", "emilio@cuelebre.test"),
    ("Fatima Benali", "fatima@ejemplo.test"),
    ("Gorka Etxeberria", "gorka@ejemplo.test"),
    ("Helena Vidal", "helena@otra.test"),
    ("Avisos", "no-responder@servicio.test"),
];
const TOPICS: [&str; 12] = [
    "Presupuesto",
    "Acta de la reunion",
    "Factura",
    "Propuesta",
    "Calendario",
    "Revision del contrato",
    "Incidencia",
    "Pedido",
    "Entrevista",
    "Borrador del informe",
    "Viaje",
    "Recordatorio",
];
const WORDS: [&str; 16] = [
    "proyecto",
    "cliente",
    "plazo",
    "equipo",
    "documento",
    "version",
    "semana",
    "reunion",
    "cambios",
    "datos",
    "entrega",
    "revision",
    "pendiente",
    "urgente",
    "gracias",
    "adjunto",
];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// Generador determinista (SplitMix64): el mismo `n` produce siempre el mismo buzón.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

struct Timestamp {
    weekday: &'static str,
    day: i64,
    month: &'static str,
    year: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

/// Fecha civil UTC a partir de segundos desde 1970 (algoritmo de Howard Hinnant).
fn timestamp(epoch: i64) -> Timestamp {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    Timestamp {
        weekday: WEEKDAYS[days.rem_euclid(7) as usize],
        day: doy - (153 * mp + 2) / 5 + 1,
        month: MONTHS[(month - 1) as usize],
        year: yoe + era * 400 + i64::from(month <= 2),
        hour: seconds / 3600,
        minute: seconds % 3600 / 60,
        second: seconds % 60,
    }
}

fn generate(count: u32) -> io::Result<()> {
    // 1 de diciembre de 2026, 12:00 UTC: el mensaje más reciente.
    const NEWEST: i64 = 1_796_126_400;
    let started = Instant::now();
    let mut imap = Imap::login(BULK_USER)?;
    let offset = imap.message_count("INBOX")?;
    let mut rng = Rng(u64::from(offset));
    // (identificador, asunto, referencias) de mensajes recientes a los que responder.
    let mut threads: Vec<(String, String, String)> = Vec::new();

    for index in 0..count {
        let number = offset + index;
        // Del más antiguo al más reciente, uno cada 0-4 horas.
        let epoch = NEWEST - i64::from(count - index) * 7200 + rng.below(7200) as i64;
        let t = timestamp(epoch);
        let (name, address) = PEOPLE[rng.below(PEOPLE.len())];
        let message_id = format!("<gen-{number}@cuelebre.test>");

        let reply_to = if !threads.is_empty() && rng.below(10) < 4 {
            Some(threads[rng.below(threads.len())].clone())
        } else {
            None
        };
        let (subject, references) = match &reply_to {
            Some((parent, subject, references)) => (
                format!("Re: {subject}"),
                format!("{references} {parent}").trim().to_owned(),
            ),
            None => {
                let topic = TOPICS[rng.below(TOPICS.len())];
                (format!("{topic} {}", 1000 + rng.below(9000)), String::new())
            }
        };

        let mut body = String::new();
        for _ in 0..(2 + rng.below(8)) {
            let words: Vec<&str> = (0..(6 + rng.below(10)))
                .map(|_| WORDS[rng.below(WORDS.len())])
                .collect();
            body.push_str(&words.join(" "));
            body.push_str(".\r\n");
        }

        let mut message = format!(
            "From: {name} <{address}>\r\nTo: Cuenta de carga <{BULK_USER}>\r\n\
             Subject: {subject}\r\n\
             Date: {}, {:02} {} {} {:02}:{:02}:{:02} +0000\r\nMessage-ID: {message_id}\r\n",
            t.weekday, t.day, t.month, t.year, t.hour, t.minute, t.second
        );
        if let Some((parent, _, _)) = &reply_to {
            message.push_str(&format!(
                "In-Reply-To: {parent}\r\nReferences: {references}\r\n"
            ));
        }
        message.push_str("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=us-ascii\r\n\r\n");
        message.push_str(&body);

        let internal_date = format!(
            "{:02}-{}-{} {:02}:{:02}:{:02} +0000",
            t.day, t.month, t.year, t.hour, t.minute, t.second
        );
        let flags = if rng.below(10) < 7 { "\\Seen" } else { "" };
        imap.append("INBOX", flags, Some(&internal_date), message.as_bytes())?;

        let root_subject = subject.trim_start_matches("Re: ").to_owned();
        threads.push((message_id, root_subject, references));
        if threads.len() > 50 {
            threads.remove(0);
        }
    }

    println!(
        "{count} correos generados en {BULK_USER} en {:.1} s ({} en total).",
        started.elapsed().as_secs_f32(),
        offset + count
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::timestamp;

    #[test]
    fn timestamp_converts_known_dates() {
        let t = timestamp(0);
        assert_eq!((t.weekday, t.day, t.month, t.year), ("Thu", 1, "Jan", 1970));
        let t = timestamp(1_796_126_400);
        assert_eq!(
            (t.weekday, t.day, t.month, t.year, t.hour),
            ("Tue", 1, "Dec", 2026, 12)
        );
        let t = timestamp(951_782_399); // 28 de febrero de 2000, 23:59:59
        assert_eq!((t.day, t.month, t.year, t.second), (28, "Feb", 2000, 59));
        let t = timestamp(951_782_400); // año bisiesto
        assert_eq!((t.weekday, t.day, t.month), ("Tue", 29, "Feb"));
    }
}
