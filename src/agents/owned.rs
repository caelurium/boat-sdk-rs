use super::PromptRequest;
use crate::{Client, Error};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};

/// Receipt for a turn sent directly to a key-owned sandbox. The VM returns
/// a signed acknowledgement; no server-generated `PromptRun` is required.
pub struct OwnedPrompt {
    /// ID generated locally and sent inside the sealed prompt.
    pub prompt_id: String,
    /// Conversation to continue, steer or interrupt.
    pub conversation_id: String,
}
fn new_id() -> String {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
impl Client {
    /// Send a prompt to an attested sandbox. Match the official owner SDK:
    /// without an explicit conversation ID, create one on this machine.
    pub async fn prompt_owned(
        &self,
        sandbox: &str,
        input: &PromptRequest,
    ) -> Result<OwnedPrompt, Error> {
        if input.new_conversation == Some(true) && input.conversation_id.is_some() {
            return Err(Error::Request);
        }
        let run = OwnedPrompt {
            prompt_id: new_id(),
            conversation_id: input.conversation_id.clone().unwrap_or_else(new_id),
        };
        let mut body = json!({"prompt":input.prompt,"conversationId":run.conversation_id,"promptId":run.prompt_id});
        for (key, value) in [
            ("agentType", input.provider.as_ref()),
            ("model", input.model.as_ref()),
            ("reasoningEffort", input.reasoning_effort.as_ref()),
        ] {
            if let Some(value) = value {
                body[key] = json!(value);
            }
        }
        if input.fast.is_some() {
            return Err(Error::RequiresSealedRoute);
        }
        self.owner_call(sandbox, "prompt", &body).await?;
        Ok(run)
    }
    /// Steer a turn through the VM and return its authenticated response.
    pub async fn steer_owned(
        &self,
        sandbox: &str,
        conversation: &str,
        message: &str,
    ) -> Result<Value, Error> {
        self.owner_call(
            sandbox,
            "steer",
            &json!({"conversationId":conversation,"message":message,"steerId":new_id()}),
        )
        .await
    }
    /// Interrupt one conversation or all conversations in this VM.
    pub async fn interrupt_owned(
        &self,
        sandbox: &str,
        conversation: Option<&str>,
    ) -> Result<Value, Error> {
        let body = conversation
            .map(|id| json!({"conversationId":id}))
            .unwrap_or_else(|| json!({}));
        self.owner_call(sandbox, "interrupt", &body).await
    }
    /// Read an authenticated page from the sandbox itself. Use the returned
    /// `latestSeq` and `epoch` to continue. Stored API events also open locally.
    pub async fn owned_conversation_page(
        &self,
        sandbox: &str,
        since: Option<u64>,
        epoch: Option<&str>,
    ) -> Result<Value, Error> {
        self.owner_call(
            sandbox,
            "conversations",
            &json!({"since":since,"epoch":epoch}),
        )
        .await
    }
}
