//! Where Seedpipe is and how to sign in to it.

use std::fmt;

use cinebox_core::normalize_base_url;

use super::error::Error;

/// A Seedpipe address with its bearer token; an empty token means none.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Server {
    pub url: String,
    pub token: String,
}

impl Server {
    pub(crate) fn base(&self) -> Result<String, Error> {
        normalize_base_url(&self.url).map_err(|_| Error::EmptyUrl)
    }

    pub(crate) fn authorize(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.token.is_empty() {
            return request;
        }

        request.bearer_auth(&self.token)
    }
}

impl fmt::Debug for Server {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Server").field("url", &self.url).field("token", &"redacted").finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_does_not_leak_the_token() {
        let server = Server { url: String::from("http://127.0.0.1:7373"), token: String::from("secret") };
        let rendered = format!("{server:?}");

        assert!(rendered.contains("127.0.0.1:7373"));
        assert!(!rendered.contains("secret"));
    }
}
