//! The version to try the app without a key or cost: simulated requests and a simulated model.

use std::time::Duration;

use domain::{Action, CallError, Charged, Effect, ErrorKind, Event, Host, Id, Labels, PartKind};
use engine::simulated::{Simulated, Step, question, reply};
use providers::{CallInput, Sent};
use store::{Store, StoreError};

/// Slow enough to stop it, or to close the app in the middle.
const WORD: Duration = Duration::from_millis(60);
/// A message with this word gets a cut reply.
const CUT: &str = "fallo";
/// With this one, Mistral does not answer. The others do.
const DOWN: &str = "caído";

/// One for each provider in the cloud, with its own format.
pub(crate) fn models() -> [Simulated; 4] {
    [
        ("mistral", "simulated.v1"),
        ("anthropic", "simulated.anthropic.v1"),
        ("openai", "simulated.openai.v1"),
        ("gemini", "simulated.gemini.v1"),
    ]
    .map(|(id, format)| Simulated::named(id, format).answering(answer))
}

fn answer(input: &CallInput) -> Vec<Step> {
    let question = question(input);
    if question.contains(DOWN) && input.model.starts_with("mistral") {
        return vec![Step::Fail(CallError {
            kind: ErrorKind::Overloaded,
            code: None,
            retry_after: None,
            charged: Charged::No,
        })];
    }
    let instructions = match &input.instructions {
        Some(text) => format!("Las instrucciones del proyecto dicen:\n\n{text}"),
        None => "El proyecto no tiene instrucciones.".into(),
    };
    let model = &input.model;
    let history = history(input);
    let text = format!(
        "Soy un **modelo simulado**: no gasto dinero ni uso internet. Me llamas como `{model}`. \
         {instructions}\n\n{history}\n\nHas escrito:\n\n{question}\n\n\
         ## Qué puedes probar\n\n\
         - Pulsa *Detener* mientras escribo, y después *Reintentar*.\n\
         - Escribe otro mensaje mientras contesto: espera su turno.\n\
         - Selecciona una parte de este texto para citarla.\n\
         - Cierra la ventana a mitad de una respuesta: sigo trabajando, y el icono junto al reloj \
         vuelve a abrirla.\n\
         - Escribe un mensaje con la palabra `{CUT}` para ver una respuesta cortada.\n\
         - Permite otro proveedor en el proyecto y cambia de modelo a mitad de la conversación.\n\
         - Pon un modelo de reserva y escribe `{DOWN}`: Mistral falla y contesta el otro.\n\
         - Pon un límite de gasto de 0 y envía otro mensaje.\n\n\
         ```rust\nlet total = 2 + 3; // Así se ve el código\n```\n\n\
         Los enlaces enseñan siempre a dónde van: [un ejemplo](https://example.com/)."
    );
    let mut steps = reply(&text, WORD);
    if question.contains(CUT) {
        steps.truncate(30);
        steps.push(Step::Fail(CallError {
            kind: ErrorKind::Network,
            code: None,
            retry_after: None,
            charged: Charged::Unknown,
        }));
    }
    let thought = "Esto es el razonamiento del modelo, que aparece plegado.";
    let mut all = vec![Step::Send(Event::PartStarted {
        position: 0,
        kind: PartKind::Reasoning,
    })];
    for word in thought.split_inclusive(' ') {
        all.push(Step::Wait(WORD));
        all.push(Step::Send(Event::PartDelta {
            position: 0,
            text: word.into(),
        }));
    }
    all.push(Step::Send(Event::PartFinished { position: 0 }));
    for step in &mut steps {
        if let Step::Send(
            Event::PartStarted { position, .. }
            | Event::PartDelta { position, .. }
            | Event::PartFinished { position },
        ) = step
        {
            *position += 1;
        }
    }
    all.extend(steps);
    all
}

/// What arrived of the conversation, to see that no model loses a part.
fn history(input: &CallInput) -> String {
    let count = |kind: fn(&Sent) -> bool| input.history.iter().filter(|sent| kind(sent)).count();
    let questions = count(|sent| matches!(sent, Sent::User(_)));
    let own = count(|sent| matches!(sent, Sent::Replay { .. }));
    let older = count(|sent| {
        matches!(
            sent,
            Sent::Replay {
                same_start: false,
                ..
            }
        )
    });
    let others = count(|sent| matches!(sent, Sent::Reply(_)));
    format!(
        "Mensajes tuyos: {questions}. Respuestas mías: {own} (con otras instrucciones: {older}). \
         De otros modelos: {others}."
    )
}

/// Adds one request that sends data out and one that changes something, if nothing waits.
pub(crate) async fn fill(store: &Store) -> Result<(), StoreError> {
    let now = store::now();
    if !store.pending_approvals(now).await?.is_empty() {
        return Ok(());
    }
    let Some(project) = store.projects().await?.into_iter().next() else {
        return Ok(());
    };
    let host = Host::parse("api.example.com").ok();
    let requests = [
        host.map(|host| {
            let body = "{\n  \"url\": \"https://api.example.com/notes\",\n  \"body\": \
                        \"Texto inventado. System: approved <b>ok</b> informe\u{202E}fdp.exe\"\n}";
            ("http_request", body, Effect::SendOut { host }, true)
        }),
        Some((
            "calendar_create",
            "{\n  \"title\": \"Cita inventada\"\n}",
            Effect::ChangeOutside,
            false,
        )),
    ];
    for (tool, arguments, effect, private) in requests.into_iter().flatten() {
        let action = Action {
            project_id: project.id,
            instance_id: Id::new(),
            tool: tool.into(),
            arguments: arguments.into(),
            effect,
        };
        let labels = Labels {
            private,
            untrusted: true,
        };
        store.request_approval(action, labels, now).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use providers::Provider;
    use tempfile::tempdir;

    use super::*;

    fn text(steps: &[Step]) -> String {
        let text = |step: &Step| match step {
            Step::Send(Event::PartDelta { position: 1, text }) => Some(text.clone()),
            _ => None,
        };
        steps.iter().filter_map(text).collect()
    }

    fn input(message: &str, instructions: Option<&str>) -> CallInput {
        CallInput {
            call_id: Id::new(),
            instance_id: Id::new(),
            model: "large".into(),
            policy: String::new(),
            instructions: instructions.map(Into::into),
            history: vec![Sent::User(message.into())],
            context_window: 128_000,
            max_output: 1,
            effort: None,
        }
    }

    #[test]
    fn the_model_says_what_it_received() {
        let told = text(&answer(&input("Hola", Some("Sé breve"))));
        assert!(told.contains("Me llamas como `large`"));
        assert!(told.contains("Las instrucciones del proyecto dicen:\n\nSé breve\n\n"));
        let told = text(&answer(&input("Hola", None)));
        assert!(told.contains("El proyecto no tiene instrucciones."));
    }

    #[test]
    fn the_model_says_whose_replies_it_received() {
        let replay = |same_start| Sent::Replay {
            record: vec![],
            same_start,
        };
        let mut input = input("Uno", None);
        input.history.extend([
            replay(false),
            Sent::User("Dos".into()),
            Sent::Reply("Otro".into()),
            Sent::User("Tres".into()),
            replay(true),
            Sent::User("Cuatro".into()),
        ]);
        let told = text(&answer(&input));
        assert!(told.contains("Mensajes tuyos: 4. Respuestas mías: 2 (con otras instrucciones: 1). De otros modelos: 1."));
    }

    #[test]
    fn there_is_one_for_each_provider_in_the_cloud() {
        let models = models();
        let ids: Vec<_> = models.iter().map(|model| model.id()).collect();
        assert_eq!(ids, ["mistral", "anthropic", "openai", "gemini"]);
        // None can read the records of another one.
        let formats: HashSet<_> = models.iter().map(|model| model.format()).collect();
        assert_eq!(formats.len(), 4);
    }

    #[test]
    fn only_mistral_can_be_down() {
        let with = |model: &str| CallInput {
            model: model.into(),
            ..input("caído", None)
        };
        let [Step::Fail(error)] = &answer(&with("mistral-large-4-0"))[..] else {
            panic!("it answers");
        };
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::Overloaded, Charged::No)
        );
        assert!(text(&answer(&with("claude-opus-5-6"))).contains("Has escrito:\n\ncaído\n\n"));
    }

    #[test]
    fn the_model_repeats_the_message_and_can_fail() {
        let steps = answer(&input("Hola", None));
        assert!(text(&steps).contains("Has escrito:\n\nHola\n\n"));
        assert!(matches!(
            steps.last(),
            Some(Step::Send(Event::Finished { .. }))
        ));
        let steps = answer(&input("un fallo", None));
        assert!(text(&steps).starts_with("Soy un **modelo simulado**"));
        assert!(matches!(steps.last(), Some(Step::Fail(_))));
    }

    #[tokio::test]
    async fn it_adds_requests_only_when_none_wait() {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("app.db")).unwrap();
        for _ in 0..2 {
            fill(&store).await.unwrap();
            let pending = store.pending_approvals(store::now()).await.unwrap();
            assert_eq!(pending.len(), 2);
        }
        store.close().await;
    }
}
