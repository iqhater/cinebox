//! HTTP-level tests against a mock Seedpipe (httpmock) instead of a live one.

use cinebox_seedpipe::{
    AddSpec, Error, MetaSpec, Server, add, files, list, open_magnet, ping, resume_list, resume_set, set_meta,
};
use httpmock::prelude::*;

/// The mock as a Seedpipe without a token.
fn seedpipe(mock: &MockServer) -> Server {
    Server { url: mock.base_url(), ..Server::default() }
}

#[tokio::test]
async fn ping_reads_the_version_from_status() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/status");
            then.status(200).json_body_obj(&serde_json::json!({"version": "1.5.0", "uptime_seconds": 1}));
        })
        .await;

    let version = ping(&seedpipe(&server)).await?;
    assert_eq!(version, "Seedpipe 1.5.0");

    Ok(())
}

#[tokio::test]
async fn ping_falls_back_to_metrics_for_the_version() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/status");
            then.status(200).json_body_obj(&serde_json::json!({"uptime_seconds": 1}));
        })
        .await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/metrics");
            then.status(200).body("seedpipe_build_info{version=\"1.2.1\",commit=\"\",profile=\"desktop\"} 1\n");
        })
        .await;

    let version = ping(&seedpipe(&server)).await?;
    assert_eq!(version, "Seedpipe 1.2.1");

    Ok(())
}

#[tokio::test]
async fn ping_maps_unauthorized_to_http_401() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/status");
            then.status(401);
        })
        .await;

    let result = ping(&seedpipe(&server)).await;
    assert!(matches!(result, Err(Error::Http(401))), "{result:?}");
}

#[tokio::test]
async fn list_parses_rows_and_skips_hashless() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/torrents");
            then.status(200).json_body_obj(&serde_json::json!([
                { "info_hash": "aa", "name": "Kept", "category": "movie" },
                { "info_hash": "bb", "name": "Temp", "temporary": true },
                { "name": "No hash" },
                { "info_hash": "", "name": "Empty hash" }
            ]));
        })
        .await;

    let rows = list(&seedpipe(&server)).await?;

    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].hash, "aa");
    assert_eq!(rows[0].title, "Kept");
    assert!(!rows[0].temporary);
    assert_eq!(rows[1].hash, "bb");
    assert!(rows[1].temporary);

    Ok(())
}

#[tokio::test]
async fn add_sends_bearer_and_parses_summary() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    let mock = server
        .mock_async(|when, then| {
            when.method(POST)
                .path("/api/v1/torrents")
                .header("authorization", "Bearer secret")
                .json_body_includes(
                    r#"{ "link": "magnet:?xt=urn:btih:aa", "title": "T", "original_title": "Original", "poster_url": "https://p/p.jpg", "category": "series", "temporary": true }"#,
                );

            then.status(201).json_body_obj(&serde_json::json!({
                "info_hash": "aa",
                "name": "Name",
                "title": "T",
                "category": "series",
                "size_bytes": 10
            }));
        })
        .await;

    let spec = AddSpec {
        link: String::from("magnet:?xt=urn:btih:aa"),
        title: String::from("T"),
        original_title: String::from("Original"),
        poster: String::from("https://p/p.jpg"),
        category: String::from("series"),
        save_to_db: false,
    };

    let signed_in = Server { url: server.base_url(), token: String::from("secret") };
    let added = add(&signed_in, &spec).await?;

    mock.assert_async().await;
    assert_eq!(added.hash, "aa");
    assert_eq!(added.size_bytes, 10);

    Ok(())
}

#[tokio::test]
async fn add_maps_a_503_to_http_error() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(POST).path("/api/v1/torrents");
            then.status(503).json_body_obj(&serde_json::json!({"type": "torrent-unavailable"}));
        })
        .await;

    let spec = AddSpec {
        link: String::from("magnet:?xt=urn:btih:aa"),
        title: String::new(),
        original_title: String::new(),
        poster: String::new(),
        category: String::new(),
        save_to_db: true,
    };

    let result = add(&seedpipe(&server), &spec).await;
    assert!(matches!(result, Err(Error::Http(503))), "{result:?}");
}

#[tokio::test]
async fn add_maps_a_504_to_files_timeout() {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(POST).path("/api/v1/torrents");
            then.status(504).json_body_obj(&serde_json::json!({"type": "metadata-timeout"}));
        })
        .await;

    let spec = AddSpec {
        link: String::from("magnet:?xt=urn:btih:aa"),
        title: String::new(),
        original_title: String::new(),
        poster: String::new(),
        category: String::new(),
        save_to_db: true,
    };

    let result = open_magnet(&seedpipe(&server), &spec, true).await;
    assert!(matches!(result, Err(Error::FilesTimeout)), "{result:?}");
}

#[tokio::test]
async fn open_magnet_retries_while_the_metadata_resolves() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    server
        .mock_async(|when, then| {
            when.method(POST).path("/api/v1/torrents");
            then.status(503).up_to_n_times(1).json_body_obj(&serde_json::json!({"type": "torrent-unavailable"}));
        })
        .await;
    server
        .mock_async(|when, then| {
            when.method(POST).path("/api/v1/torrents");
            then.status(201).json_body_obj(&serde_json::json!({"info_hash": "aa", "name": "Name"}));
        })
        .await;
    server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/torrents/aa/files");
            then.status(200).json_body_obj(&serde_json::json!([]));
        })
        .await;

    let spec = AddSpec {
        link: String::from("magnet:?xt=urn:btih:aa"),
        title: String::new(),
        original_title: String::new(),
        poster: String::new(),
        category: String::new(),
        save_to_db: true,
    };

    let opened = open_magnet(&seedpipe(&server), &spec, true).await?;

    assert_eq!(opened.hash, "aa");

    Ok(())
}

#[tokio::test]
async fn files_read_paths_and_zero_based_indexes() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    let mock = server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/torrents/aa/files");
            then.status(200).json_body_obj(&serde_json::json!([
                {
                    "index": 0,
                    "path": ["Show", "S01E01.mkv"],
                    "bytes": 10,
                    "stream": "/stream/aa/0/S01E01.mkv",
                    "resume_position_ms": 2500,
                    "resume_in_progress": true
                }
            ]));
        })
        .await;

    let rows = files(&seedpipe(&server), "aa").await?;

    mock.assert_async().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].index, 0);
    assert_eq!(rows[0].path, "Show/S01E01.mkv");
    assert!((rows[0].timecode - 2.5).abs() < f64::EPSILON);

    Ok(())
}

#[tokio::test]
async fn set_meta_patches_the_details_it_has() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    let mock = server
        .mock_async(|when, then| {
            when.method(PATCH).path("/api/v1/torrents/aa").json_body_includes(
                r#"{ "title": "T", "original_title": "O", "poster_url": "P", "category": "series" }"#,
            );
            then.status(200).json_body_obj(&serde_json::json!({"info_hash": "aa"}));
        })
        .await;

    let meta = MetaSpec { hash: "aa", title: "T", original_title: "O", poster: "P", category: "series" };
    set_meta(&seedpipe(&server), meta).await?;

    mock.assert_async().await;

    Ok(())
}

#[tokio::test]
async fn resume_list_decodes_entries() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    let mock = server
        .mock_async(|when, then| {
            when.method(GET).path("/api/v1/resume").query_param("limit", "100");
            then.status(200).body("[]");
        })
        .await;

    let rows = resume_list(&seedpipe(&server)).await?;

    mock.assert_async().await;
    assert_eq!(rows, Vec::new());

    Ok(())
}

#[tokio::test]
async fn resume_set_uses_milliseconds() -> Result<(), Error> {
    let server = MockServer::start_async().await;
    let mock = server
        .mock_async(|when, then| {
            when.method(PUT)
                .path("/api/v1/torrents/aa/files/2/resume")
                .json_body_includes(r#"{ "position_ms": 1500, "duration_ms": 60000 }"#);
            then.status(204);
        })
        .await;

    resume_set(&seedpipe(&server), "aa", 2, 1500, Some(60_000)).await?;

    mock.assert_async().await;

    Ok(())
}
