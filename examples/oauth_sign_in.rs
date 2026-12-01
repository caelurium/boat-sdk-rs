use boat_sdk::{oauth::BoatOAuth, Client};
use std::io;

// Register a public (no-secret) app with http://localhost/callback.
// This small example uses a pasted callback instead of running a local listener.
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let oauth = BoatOAuth::public(
        &std::env::var("BOAT_CLIENT_ID")?,
        "http://localhost/callback",
    )
    .await?;
    let pending = oauth.begin(&["account.read"])?;
    println!(
        "Open this URL:\n{}\nPaste the full redirected URL:",
        pending.authorization_url()
    );
    let callback = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        Ok::<_, io::Error>(line)
    })
    .await??;
    let tokens = pending.exchange(callback.trim()).await?;
    if tokens.scopes.iter().any(|s| s == "account.read") {
        let me = Client::from_access_token(tokens.access_token.expose_secret())?
            .me()
            .await?;
        println!("Boat user: {}", me.user.id.as_deref().unwrap_or("unknown"));
    }
    Ok(())
}
