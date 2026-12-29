//! Parser failures never expose the API key through the request URL.

use cinebox_core::{MediaKind, ParserKind};
use cinebox_indexer::{SearchQuery, ping, search};
use cinebox_net::NetConfig;
use httpmock::prelude::*;

const API_KEY: &str = "0123456789abcdef0123456789abcdef";

fn error_text(error: &dyn std::error::Error) -> String {
    let mut out = error.to_string();
    let mut cause = error.source();

    while let Some(source) = cause {
        out.push_str(": ");
        out.push_str(&source.to_string());
        cause = source.source();
    }

    out
}

fn query() -> SearchQuery {
    SearchQuery {
        query: String::from("Dune"),
        title: String::from("Dune"),
        original_title: String::new(),
        year: Some(2021),
        kind: MediaKind::Movie,
        is_anime: false,
        genres: Vec::new(),
    }
}

#[tokio::test]
async fn a_refused_connection_hides_the_api_key() {
    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else { panic!("cannot bind a loopback port") };
    let Ok(addr) = listener.local_addr() else { panic!("cannot read the loopback address") };
    drop(listener);

    let result = ping(ParserKind::Jackett, &format!("http://{addr}"), API_KEY, &NetConfig::direct()).await;
    let Err(error) = result else { panic!("a closed port must fail") };

    let text = error_text(&error);
    assert!(!text.contains(API_KEY), "the error leaks the api key: {text}");
}

#[tokio::test]
async fn a_broken_answer_hides_the_api_key() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(GET).path("/api/v2.0/indexers/all/results");
        then.status(200).body("not json");
    });

    let result = search(ParserKind::Jackett, &server.base_url(), API_KEY, &query(), &NetConfig::direct()).await;
    let Err(error) = result else { panic!("a non-json body must fail") };
    mock.assert();

    let text = error_text(&error);
    assert!(!text.contains(API_KEY), "the error leaks the api key: {text}");
}
