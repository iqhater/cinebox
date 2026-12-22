//! Bearer auth header for the player's stream requests. Never log the return value.

/// `Authorization: Bearer …`. `None` when the token is empty.
#[must_use]
pub fn bearer_auth_header(token: &str) -> Option<String> {
    if token.is_empty() {
        return None;
    }

    Some(format!("Authorization: Bearer {token}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_token_skips_header() {
        assert_eq!(bearer_auth_header(""), None);
    }

    #[test]
    fn encodes_token() {
        let header = bearer_auth_header("abc-123");
        assert_eq!(header.as_deref(), Some("Authorization: Bearer abc-123"));
    }
}
