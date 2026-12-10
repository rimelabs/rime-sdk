//! Let Prism speak first and check on a silent caller. Run from this checkout
//! with RIME_API_KEY set. The example sends no audio, so the caller stays
//! silent: Prism greets, says each silence prompt, then ends the call.
use futures_util::StreamExt;
use rimelabs_sdk::{
    realtime::{
        Greeting, RealtimeConnectOptions, RealtimeEvent, SilencePrompts, SilencePromptsThen,
        SpokenLine,
    },
    Client,
};
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().build()?;
    let options = RealtimeConnectOptions::default()
        .greeting(Greeting::new(SpokenLine::Text(
            "Thanks for calling. How can I help?".into(),
        )))
        .silence_prompts(
            SilencePrompts::new(
                15000,
                vec![
                    SpokenLine::Instruction("Ask if the caller is still there.".into()),
                    SpokenLine::Text("I'll end the call now. Goodbye.".into()),
                ],
            )
            .then(SilencePromptsThen::End),
        );
    let session = client.realtime().connect(options).await?;
    // Two 15-second silences and three short replies fit well within this bound.
    let result = tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let mut events = session.events()?;
        while let Some(event) = events.next().await {
            match event {
                Ok(event) => match event.payload {
                    RealtimeEvent::ResponseStarted { cause, .. } => println!("[{cause}]"),
                    RealtimeEvent::TextDone { text, .. } => println!("Prism: {text}"),
                    RealtimeEvent::ResponseEnded { status, .. } if status != "completed" => {
                        return Err(format!("reply ended with status {status}").into());
                    }
                    RealtimeEvent::Fault(fault) => return Err(fault.into()),
                    _ => {}
                },
                Err(error)
                    if error
                        .realtime_idle_timeout()
                        .is_some_and(|idle| idle.reason == "silence_prompts") =>
                {
                    println!("Prism ended the call after the silence prompts.");
                    break;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await;
    client.close().await;
    result??;
    Ok(())
}
