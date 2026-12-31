//! Movie/TV details and person combined credits (HTTP).

use cinebox_core::{CatalogItem, MediaDetails, MediaKind, PersonDetails, TmdbId};
use cinebox_net::NetConfig;

use crate::catalog_map::catalog_items_from;
use crate::details_dto::{CollectionBody, MediaBody, PersonBody, TranslationsBody};
use crate::details_map::{MAX_ROW, media_from_body, overview_from_translations, person_from_body};
use crate::{Api, Error, send_json};

const DETAILS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);
const MEDIA_APPENDS: &str =
    "credits,videos,recommendations,similar,release_dates,content_ratings,alternative_titles,watch/providers";

pub(crate) async fn fetch_media(
    api: &Api,
    kind: MediaKind,
    id: TmdbId,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<MediaDetails, Error> {
    let method = match kind {
        MediaKind::Movie => "movie",
        MediaKind::Tv => "tv",
        MediaKind::Person => return Err(Error::UnsupportedKind),
    };

    let url = api.url(&format!("{method}/{}", id.get()));
    let mut body: MediaBody = send_json(net, |client| {
        let builder = api.get(client, &url).timeout(DETAILS_TIMEOUT);
        let mut request = builder.query(&[("append_to_response", MEDIA_APPENDS)]);

        if let Some(language) = language.filter(|s| !s.is_empty()) {
            request = request.query(&[("language", language)]);
        }

        request
    })
    .await?;

    if body.overview.as_deref().is_none_or(|overview| overview.trim().is_empty()) {
        let translations_url = api.url(&format!("{method}/{}/translations", id.get()));
        let original_language = body.original_language.as_deref();
        let fallback = fallback_overview(net, api, &translations_url, language, original_language).await;

        if let Some(overview) = fallback {
            body.overview = Some(overview);
        }
    }

    let (mut details, collection_id) = media_from_body(body, kind, language)?;
    if let Some(col_id) = collection_id {
        match fetch_collection(net, api, col_id, language).await {
            Ok(items) => details.collection = items,
            Err(error) => {
                tracing::warn!(%error, collection = col_id, "tmdb collection fetch failed");
            }
        }
    }

    Ok(details)
}

pub(crate) async fn fetch_person(
    api: &Api,
    id: TmdbId,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<PersonDetails, Error> {
    let url = api.url(&format!("person/{}", id.get()));
    let body: PersonBody = send_json(net, |client| {
        let builder = api.get(client, &url).timeout(DETAILS_TIMEOUT);
        let mut request = builder.query(&[("append_to_response", "combined_credits")]);

        if let Some(language) = language.filter(|s| !s.is_empty()) {
            request = request.query(&[("language", language)]);
        }

        request
    })
    .await?;

    person_from_body(body)
}

/// Overview in another language when the requested one has none: TMDB may hold a translation
/// record with an empty overview while the original or English text is filled in.
/// A failed fallback request only leaves the card without an overview.
async fn fallback_overview(
    net: &NetConfig,
    api: &Api,
    url: &str,
    language: Option<&str>,
    original_language: Option<&str>,
) -> Option<String> {
    let body: Result<TranslationsBody, Error> =
        send_json(net, |client| api.get(client, url).timeout(DETAILS_TIMEOUT)).await;

    let body = match body {
        Ok(body) => body,
        Err(error) => {
            tracing::warn!(%error, "tmdb translations fetch failed");
            return None;
        }
    };

    overview_from_translations(body.translations.as_deref().unwrap_or(&[]), language, original_language)
}

async fn fetch_collection(
    net: &NetConfig,
    api: &Api,
    id: u32,
    language: Option<&str>,
) -> Result<Vec<CatalogItem>, Error> {
    let url = api.url(&format!("collection/{id}"));
    let body: CollectionBody = send_json(net, |client| {
        let mut request = api.get(client, &url).timeout(DETAILS_TIMEOUT);

        if let Some(language) = language.filter(|s| !s.is_empty()) {
            request = request.query(&[("language", language)]);
        }

        request
    })
    .await?;

    Ok(catalog_items_from(body.parts.unwrap_or_default(), Some(MediaKind::Movie), MAX_ROW))
}

#[cfg(test)]
mod tests {
    use httpmock::prelude::*;

    use super::*;

    fn keyless_api(server: &MockServer) -> Api {
        let Ok(api) = Api::new(&format!("{}/3", server.base_url()), None) else { panic!("a keyless local api") };

        api
    }

    fn movie_json(overview: &str) -> String {
        format!(r#"{{"id":42,"title":"Dune","original_language":"en","overview":"{overview}"}}"#)
    }

    #[tokio::test]
    async fn empty_overview_falls_back_to_translations() {
        let server = MockServer::start();

        let movie_mock = server.mock(|when, then| {
            when.method(GET).path("/3/movie/42").query_param("language", "ru-RU");
            then.status(200).header("content-type", "application/json").body(movie_json(""));
        });

        let translations_mock = server.mock(|when, then| {
            when.method(GET).path("/3/movie/42/translations");
            then.status(200).header("content-type", "application/json").body(
                r#"{"id":42,"translations":[
                    {"iso_639_1":"ru","iso_3166_1":"RU","data":{"title":"Дюна","overview":""}},
                    {"iso_639_1":"en","iso_3166_1":"US","data":{"title":"Dune","overview":"Sand."}}
                ]}"#,
            );
        });

        let result =
            fetch_media(&keyless_api(&server), MediaKind::Movie, TmdbId::new(42), Some("ru-RU"), &NetConfig::direct())
                .await;

        let Ok(details) = result else { panic!("a movie with a fallback overview") };

        assert_eq!(details.overview.as_deref(), Some("Sand."));
        movie_mock.assert();
        translations_mock.assert();
    }

    #[tokio::test]
    async fn present_overview_skips_translations() {
        let server = MockServer::start();

        let movie_mock = server.mock(|when, then| {
            when.method(GET).path("/3/tv/7").query_param("language", "ru-RU");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"id":7,"name":"Show","original_language":"en","overview":"Описание."}"#);
        });

        let translations_mock = server.mock(|when, then| {
            when.method(GET).path("/3/tv/7/translations");
            then.status(200).header("content-type", "application/json").body(r#"{"translations":[]}"#);
        });

        let result =
            fetch_media(&keyless_api(&server), MediaKind::Tv, TmdbId::new(7), Some("ru-RU"), &NetConfig::direct())
                .await;

        let Ok(details) = result else { panic!("a show with its own overview") };

        assert_eq!(details.overview.as_deref(), Some("Описание."));
        movie_mock.assert();
        assert_eq!(translations_mock.calls(), 0);
    }

    #[tokio::test]
    async fn translations_failure_keeps_the_card() {
        let server = MockServer::start();

        let movie_mock = server.mock(|when, then| {
            when.method(GET).path("/3/movie/42").query_param("language", "uk-UA");
            then.status(200).header("content-type", "application/json").body(movie_json(""));
        });

        let translations_mock = server.mock(|when, then| {
            when.method(GET).path("/3/movie/42/translations");
            then.status(500).body("boom");
        });

        let result =
            fetch_media(&keyless_api(&server), MediaKind::Movie, TmdbId::new(42), Some("uk-UA"), &NetConfig::direct())
                .await;

        let Ok(details) = result else { panic!("a card without its fallback request") };

        assert_eq!(details.overview, None);
        movie_mock.assert();
        translations_mock.assert();
    }
}
