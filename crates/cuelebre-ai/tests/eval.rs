// SPDX-License-Identifier: GPL-3.0-only

//! Consultas para medir la búsqueda por significado con un modelo de verdad.
//!
//! No es una prueba: no falla por mala puntería, solo cuenta. Se pasa contra
//! el servicio que se quiera probar:
//!
//! ```sh
//! CUELEBRE_EVAL_URL=http://localhost:11434/v1 CUELEBRE_EVAL_MODEL=bge-m3 \
//!   cargo test -p cuelebre-ai --test eval -- --ignored --nocapture
//! ```
//!
//! `CUELEBRE_EVAL_KEY` es la clave, si el servicio la pide. Los correos son
//! inventados.

use cuelebre_ai::config::{Endpoint, Kind, Secret};
use cuelebre_core::store::RemoteState;
use cuelebre_core::{FolderRole, Store, mime};

const A: &str = "a";

/// Remitente, asunto y texto.
const MAILS: &[(&str, &str, &str)] = &[
    (
        "pagos@nube.example",
        "Recibo de marzo",
        "Adjuntamos el recibo del alojamiento de tu dominio. Importe: 48 euros. Se cargará en tu tarjeta el día 5.",
    ),
    (
        "diana@cuelebre.test",
        "¿Viernes?",
        "¿Te apuntas a comer el viernes? Han abierto un sitio nuevo cerca de la oficina y tienen menú del día.",
    ),
    (
        "renfe@tren.example",
        "Tu billete",
        "Aquí tienes el billete para tu trayecto Oviedo-Madrid del lunes a las 7:10. Coche 4, plaza 12A.",
    ),
    (
        "jose@reformas.example",
        "Presupuesto",
        "Te paso lo que costaría cambiar el suelo del estudio por madera y pintar las paredes. Tardaríamos dos semanas.",
    ),
    (
        "rrhh@empresa.example",
        "Días libres",
        "Te quedan 9 días de vacaciones por disfrutar este año. Recuerda pedirlos antes de noviembre.",
    ),
    (
        "soporte@banco.example",
        "Nueva tarjeta",
        "Tu tarjeta caduca el mes que viene. Te enviamos la nueva por correo postal a tu domicilio.",
    ),
    (
        "ines@colegio.example",
        "Reunión de familias",
        "La reunión con las familias de 3.º B será el martes a las 17:30 en el aula de música.",
    ),
    (
        "lab@clinica.example",
        "Resultados",
        "Ya están disponibles los resultados de tu analítica de sangre. Puedes recogerlos o verlos en la web.",
    ),
    (
        "john@partner.example",
        "Contract draft",
        "Please find attached the draft agreement. We would need your signature before the end of the month.",
    ),
    (
        "noreply@aerolinea.example",
        "Check-in abierto",
        "Ya puedes facturar para tu vuelo a Lisboa del sábado. Recuerda que el equipaje de mano va incluido.",
    ),
    (
        "carlos@cuelebre.test",
        "Fecha de lanzamiento",
        "Por mi parte, el 21 encaja para sacar la versión nueva, siempre que la imprenta confirme.",
    ),
    (
        "comunidad@vecinos.example",
        "Derrama",
        "En la junta se aprobó arreglar el tejado. A cada vivienda le corresponde un pago extraordinario de 320 euros.",
    ),
];

/// Lo que se pregunta y el asunto del correo que debería salir.
const QUERIES: &[(&str, &str)] = &[
    ("la factura del hosting", "Recibo de marzo"),
    ("quedar para almorzar", "¿Viernes?"),
    ("a qué hora sale mi tren", "Tu billete"),
    ("cuánto cuesta la obra del piso", "Presupuesto"),
    ("cuántas vacaciones me quedan", "Días libres"),
    ("mi tarjeta de crédito va a caducar", "Nueva tarjeta"),
    ("tutoría del cole", "Reunión de familias"),
    ("análisis médicos", "Resultados"),
    ("el acuerdo que hay que firmar", "Contract draft"),
    ("when is my flight", "Check-in abierto"),
    ("cuándo publicamos", "Fecha de lanzamiento"),
    ("gastos de la comunidad de vecinos", "Derrama"),
];

#[tokio::test]
#[ignore = "necesita un servicio de vectores: CUELEBRE_EVAL_URL y CUELEBRE_EVAL_MODEL"]
async fn questions_find_the_right_mail() {
    let (Ok(url), Ok(model)) = (
        std::env::var("CUELEBRE_EVAL_URL"),
        std::env::var("CUELEBRE_EVAL_MODEL"),
    ) else {
        println!("Sin CUELEBRE_EVAL_URL y CUELEBRE_EVAL_MODEL no hay nada que medir.");
        return;
    };
    let endpoint = Endpoint {
        id: "eval".into(),
        name: "Evaluación".into(),
        kind: Kind::OpenAi,
        base_url: url,
        header_names: Vec::new(),
        models: Vec::new(),
        capabilities: None,
        prices: Vec::new(),
    };
    let secret = Secret {
        key: std::env::var("CUELEBRE_EVAL_KEY").unwrap_or_default(),
        headers: Vec::new(),
    };
    let embedder = cuelebre_ai::connect_embedder(&endpoint, secret, &model).unwrap();
    let id = embedder.id();

    let mut store = Store::open_in_memory().unwrap();
    store.upsert_account(A, "ana@cuelebre.test", "Ana").unwrap();
    let inbox = store
        .upsert_folder(A, "INBOX", Some("/"), Some(FolderRole::Inbox), true)
        .unwrap();
    for (uid, (from, subject, body)) in MAILS.iter().enumerate() {
        let raw = format!(
            "From: {from}\r\nTo: ana@cuelebre.test\r\nSubject: {subject}\r\n\
             Date: Mon, 02 Mar 2026 10:00:00 +0000\r\nMessage-ID: <{uid}@eval>\r\n\r\n{body}\r\n"
        );
        let parsed = mime::parse(A, raw.as_bytes()).unwrap();
        let state = RemoteState {
            uid: uid as u32 + 1,
            size: 100,
            ..RemoteState::default()
        };
        store
            .upsert_message(A, inbox, &state, &parsed, true)
            .unwrap();
    }
    for message in store.passages_pending(A, &id, 1000).unwrap() {
        let texts = store.passages_of(message.message_pk).unwrap();
        let vectors = embedder.embed(&texts).await.unwrap();
        let passages: Vec<(String, Vec<f32>)> = texts.into_iter().zip(vectors).collect();
        store
            .save_passages(A, &message.stable_id, &id, &passages)
            .unwrap();
    }

    let (mut first, mut top3) = (0, 0);
    for (query, expected) in QUERIES {
        let vector = embedder
            .embed(&[(*query).to_owned()])
            .await
            .unwrap()
            .remove(0);
        let found = store
            .hybrid_search(A, query, 5, Some((&id, &vector)))
            .unwrap();
        let place = found
            .iter()
            .position(|found| found.thread.subject == *expected);
        first += usize::from(place == Some(0));
        top3 += usize::from(place.is_some_and(|place| place < 3));
        println!(
            "{:<40} {}",
            query,
            place.map_or("no sale".to_owned(), |place| format!(
                "puesto {}",
                place + 1
            ))
        );
    }
    let total = QUERIES.len();
    println!(
        "\n{model}: el primero en {first} de {total}; entre los tres primeros en {top3} de {total}."
    );
}
