//! Renewing Claude Code's OAuth token the way Claude Code does (D14), so the
//! usage figures do not go stale while Claude Code is not running. Pure: the
//! provider does the request and the write. Nothing here derives `Debug`, and
//! no error quotes the file or an answer, as both hold tokens.

use serde_json::{Map, Value, json};

/// Claude Code's token endpoint.
pub const URL: &str = "https://platform.claude.com/v1/oauth/token";
/// Claude Code's public OAuth client.
const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
/// How long past expiry to leave a running Claude Code to renew it first, in
/// milliseconds.
const GRACE: u64 = 30_000;

/// Whether a token that expires at `expires_at` (ms since 1970) is due for
/// renewal by Nutch at `now` (ms).
pub fn due(expires_at: Option<u64>, now: u64) -> bool {
    expires_at.is_some_and(|at| now >= at.saturating_add(GRACE))
}

fn oauth(file: &Value) -> Option<&Map<String, Value>> {
    file.get("claudeAiOauth")?.as_object()
}

/// The body of the refresh request for the credentials file `file`, or `None`
/// without a refresh token.
pub fn request(file: &str) -> Option<String> {
    let file: Value = serde_json::from_str(file).ok()?;
    let oauth = oauth(&file)?;
    // Claude Code empties it once a refresh has failed for good.
    let refresh = oauth
        .get("refreshToken")?
        .as_str()
        .filter(|r| !r.is_empty())?;
    let client = oauth
        .get("clientId")
        .and_then(Value::as_str)
        .unwrap_or(CLIENT_ID);
    let mut body = json!({
        "grant_type": "refresh_token",
        "refresh_token": refresh,
        "client_id": client,
    });
    let scopes: Vec<&str> = oauth
        .get("scopes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !scopes.is_empty() {
        body["scope"] = Value::from(scopes.join(" "));
    }
    Some(body.to_string())
}

/// The credentials file `file` with the tokens of `answer` in it, received at
/// `now` (ms since 1970). Every other field is kept as it was. `None` when
/// the answer has no token.
pub fn apply(file: &str, answer: &str, now: u64) -> Option<String> {
    let mut file: Value = serde_json::from_str(file).ok()?;
    let answer: Value = serde_json::from_str(answer).ok()?;
    let access = answer.get("access_token")?.as_str()?;
    let oauth = file.get_mut("claudeAiOauth")?.as_object_mut()?;
    oauth.insert("accessToken".into(), access.into());
    // Without a new refresh token the old one stays good.
    if let Some(refresh) = answer.get("refresh_token").and_then(Value::as_str) {
        oauth.insert("refreshToken".into(), refresh.into());
    }
    if let Some(seconds) = answer.get("expires_in").and_then(Value::as_u64) {
        oauth.insert(
            "expiresAt".into(),
            now.saturating_add(seconds.saturating_mul(1000)).into(),
        );
    }
    if let Some(scope) = answer.get("scope").and_then(Value::as_str) {
        let scopes: Vec<Value> = scope.split_whitespace().map(Value::from).collect();
        oauth.insert("scopes".into(), scopes.into());
    }
    Some(file.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"claudeAiOauth":{"accessToken":"old-a","refreshToken":"old-r","expiresAt":1000,"scopes":["user:inference","user:profile"],"subscriptionType":"max"},"other":{"x":1}}"#;

    #[test]
    fn waits_a_little_past_expiry() {
        assert!(!due(None, 10_000_000));
        assert!(!due(Some(1_000), 1_000));
        assert!(!due(Some(1_000), 1_000 + GRACE - 1));
        assert!(due(Some(1_000), 1_000 + GRACE));
    }

    #[test]
    fn asks_with_the_refresh_token_and_scopes() {
        let body: Value = serde_json::from_str(&request(FILE).unwrap()).unwrap();
        assert_eq!(body["grant_type"], "refresh_token");
        assert_eq!(body["refresh_token"], "old-r");
        assert_eq!(body["client_id"], CLIENT_ID);
        assert_eq!(body["scope"], "user:inference user:profile");
        assert_eq!(request(r#"{"claudeAiOauth":{"accessToken":"a"}}"#), None);
        assert_eq!(
            request(r#"{"claudeAiOauth":{"accessToken":"","refreshToken":""}}"#),
            None
        );
        let own = request(r#"{"claudeAiOauth":{"refreshToken":"r","clientId":"c"}}"#).unwrap();
        assert!(own.contains(r#""client_id":"c""#));
        assert_eq!(request("not json"), None);
    }

    #[test]
    fn writes_the_new_tokens_and_keeps_the_rest() {
        let answer = r#"{"access_token":"new-a","refresh_token":"new-r","expires_in":28800,"scope":"user:inference user:profile"}"#;
        let text = apply(FILE, answer, 5_000).unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        let oauth = &file["claudeAiOauth"];
        assert_eq!(oauth["accessToken"], "new-a");
        assert_eq!(oauth["refreshToken"], "new-r");
        assert_eq!(oauth["expiresAt"], 5_000 + 28_800_000);
        assert_eq!(oauth["subscriptionType"], "max");
        assert_eq!(file["other"]["x"], 1);
        // Keys stay in their order.
        assert!(text.starts_with(r#"{"claudeAiOauth":{"accessToken":"new-a","refreshToken""#));
    }

    #[test]
    fn keeps_the_refresh_token_when_none_comes_back() {
        let text = apply(FILE, r#"{"access_token":"new-a","expires_in":60}"#, 0).unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["claudeAiOauth"]["refreshToken"], "old-r");
        assert_eq!(file["claudeAiOauth"]["scopes"][1], "user:profile");
        assert_eq!(apply(FILE, r#"{"error":"invalid_grant"}"#, 0), None);
    }
}
