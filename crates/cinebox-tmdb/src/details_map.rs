//! Pure TMDB JSON → domain mapping (no HTTP).

use cinebox_core::{
    CreditPerson, MediaDetails, MediaKind, MediaPlatform, PersonDetails, TmdbId, Trailer, decode_certification,
    normalize_tmdb_path, year_from_date,
};

use crate::Error;
use crate::catalog_map::catalog_items_from;
use crate::details_dto::{
    BrandRef, CertDate, CombinedCredits, ContentRating, CreditRaw, CreditsBlock, MediaBody, PersonBody, ReleaseCountry,
    TranslationRaw, VideoRaw, WatchProvider,
};

pub(crate) const MAX_CAST: usize = 20;
pub(crate) const MAX_ROW: usize = 20;
pub(crate) const MAX_PERSON_CREDITS: usize = 40;
const MAX_PLATFORMS: usize = 6;

#[derive(Clone, Copy)]
enum CreditSource {
    Cast,
    Crew,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "`Option::filter` hands its predicate a reference")]
fn is_positive(id: &u32) -> bool {
    *id > 0
}

pub(crate) fn media_from_body(
    body: MediaBody,
    kind: MediaKind,
    language: Option<&str>,
) -> Result<(MediaDetails, Option<u32>), Error> {
    let Some(id) = body.id.filter(is_positive) else {
        return Err(Error::IncompletePayload);
    };

    let runtime = pick_runtime(&body);
    let romanized = pick_romanized(&body);
    let certification = pick_certification(&body, language);
    let platforms = pick_platforms(&body, kind, language);

    let title = match kind {
        MediaKind::Movie => body.title.or(body.name),
        MediaKind::Tv => body.name.or(body.title),
        MediaKind::Person => None,
    }
    .filter(|t| !t.is_empty())
    .ok_or(Error::IncompletePayload)?;

    let original = match kind {
        MediaKind::Movie => body.original_title.or(body.original_name),
        MediaKind::Tv => body.original_name.or(body.original_title),
        MediaKind::Person => None,
    }
    .filter(|t| !t.is_empty() && *t != title);

    let date = match kind {
        MediaKind::Movie => body.release_date.as_deref(),
        MediaKind::Tv => body.first_air_date.as_deref(),
        MediaKind::Person => None,
    };

    let countries = if kind == MediaKind::Tv {
        body.origin_country.unwrap_or_default().into_iter().filter(|c| !c.is_empty()).collect()
    } else {
        names(body.production_countries.unwrap_or_default().into_iter().filter_map(|c| c.name))
    };

    let credits = body.credits.unwrap_or(CreditsBlock { cast: None, crew: None });

    let directors = credits
        .crew
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.job.as_deref() == Some("Director"))
        .filter_map(|c| credit_person(c, CreditSource::Crew))
        .collect();

    // TMDB billing order; entries without `order` go last.
    let mut cast: Vec<(u32, CreditPerson)> = credits
        .cast
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| {
            let order = c.order.unwrap_or(u32::MAX);

            credit_person(c, CreditSource::Cast).map(|person| (order, person))
        })
        .collect();

    cast.sort_by_key(|(order, _)| *order);
    cast.truncate(MAX_CAST);

    let cast: Vec<CreditPerson> = cast.into_iter().map(|(_, person)| person).collect();
    let collection_id = body.belongs_to_collection.and_then(|collection| collection.id.filter(is_positive));

    let genre_rows = body.genres.unwrap_or_default();
    let genre_ids = genre_rows.iter().filter_map(|genre| genre.id.filter(is_positive)).collect();

    Ok((
        MediaDetails {
            id: TmdbId::new(id),
            kind,
            title,
            original_title: original,
            romanized_title: romanized,
            original_language: nonempty(body.original_language),
            tagline: nonempty(body.tagline),
            overview: nonempty(body.overview),
            year: date.and_then(year_from_date),
            released: date.and_then(|d| nonempty(Some(d.to_owned()))),
            status: nonempty(body.status),
            runtime_minutes: runtime,
            number_of_seasons: body.number_of_seasons.filter(|n| *n > 0),
            number_of_episodes: body.number_of_episodes.filter(|n| *n > 0),
            certification,
            vote: body.vote_average.filter(|v| *v > 0.0),
            budget: body.budget.filter(|b| *b > 0),
            genre_ids,
            genres: names(genre_rows.into_iter().filter_map(|g| g.name)),
            countries,
            platforms,
            poster_path: nonempty(body.poster_path),
            backdrop_path: nonempty(body.backdrop_path),
            directors,
            cast,
            collection: Vec::new(),
            recommendations: catalog_items_from(
                body.recommendations.and_then(|b| b.results).unwrap_or_default(),
                Some(kind),
                MAX_ROW,
            ),
            similar: catalog_items_from(body.similar.and_then(|b| b.results).unwrap_or_default(), Some(kind), MAX_ROW),
            trailers: trailers_from(body.videos.and_then(|v| v.results).unwrap_or_default()),
        },
        collection_id,
    ))
}

/// Overview in another language when the requested one is missing or empty: TMDB keeps a translation
/// record per language, and it can hold an empty `overview` while the original or English text is filled.
/// Tried in order: the requested language (its region first), the original language, English, any
/// translation.
pub(crate) fn overview_from_translations(
    translations: &[TranslationRaw],
    language: Option<&str>,
    original_language: Option<&str>,
) -> Option<String> {
    if let Some((wanted, region)) = language.and_then(split_language_tag)
        && let Some(overview) = overview_for(translations, wanted, region)
    {
        return Some(overview);
    }

    if let Some((wanted, region)) = original_language.and_then(split_language_tag)
        && let Some(overview) = overview_for(translations, wanted, region)
    {
        return Some(overview);
    }

    if let Some(overview) = overview_for(translations, "en", None) {
        return Some(overview);
    }

    translations.iter().find_map(translation_overview).map(str::to_owned)
}

fn overview_for(translations: &[TranslationRaw], language: &str, region: Option<&str>) -> Option<String> {
    if let Some(region) = region {
        let exact = translations
            .iter()
            .filter(|row| row_is_language(row, language) && row_matches_region(row, region))
            .find_map(translation_overview);

        if let Some(overview) = exact {
            return Some(overview.to_owned());
        }
    }

    translations.iter().filter(|row| row_is_language(row, language)).find_map(translation_overview).map(str::to_owned)
}

fn split_language_tag(tag: &str) -> Option<(&str, Option<&str>)> {
    let tag = tag.trim();
    if tag.is_empty() {
        return None;
    }

    let (language, region) = tag.split_once(['-', '_']).unwrap_or((tag, ""));
    let language = language.trim();
    if language.is_empty() {
        return None;
    }

    Some((language, (!region.is_empty()).then_some(region)))
}

fn row_is_language(row: &TranslationRaw, language: &str) -> bool {
    row.iso_639_1.as_deref().is_some_and(|code| code.eq_ignore_ascii_case(language))
}

fn row_matches_region(row: &TranslationRaw, region: &str) -> bool {
    row.iso_3166_1.as_deref().is_some_and(|code| code.eq_ignore_ascii_case(region))
}

fn translation_overview(row: &TranslationRaw) -> Option<&str> {
    let overview = row.data.as_ref()?.overview.as_deref()?;

    (!overview.trim().is_empty()).then_some(overview)
}

fn pick_certification(body: &MediaBody, language: Option<&str>) -> Option<String> {
    let tv = body.content_ratings.as_ref().and_then(|block| block.results.as_deref()).unwrap_or(&[]);

    let movie = body.release_dates.as_ref().and_then(|block| block.results.as_deref()).unwrap_or(&[]);

    for region in preferred_regions(language) {
        if let Some(rating) = tv.iter().find_map(|row| rating_for_region(row, &region)) {
            return decode_certification(&rating);
        }
        if let Some(cert) = movie.iter().find_map(|row| movie_cert_for_region(row, &region)) {
            return decode_certification(&cert);
        }
    }

    tv.iter()
        .find_map(|row| nonempty_ref(row.rating.as_deref()))
        .or_else(|| movie.iter().find_map(|row| row.release_dates.as_ref().and_then(|dates| first_cert(dates))))
        .and_then(|raw| decode_certification(&raw))
}

/// Streaming services for the viewer's region; series fall back to their TV networks.
fn pick_platforms(body: &MediaBody, kind: MediaKind, language: Option<&str>) -> Vec<MediaPlatform> {
    let regions = body.watch_providers.as_ref().and_then(|block| block.results.as_ref());

    for region in preferred_regions(language) {
        let Some(country) = regions.and_then(|regions| regions.get(&region)) else { continue };
        let platforms = platforms_from_providers(country.flatrate.as_deref().unwrap_or(&[]));
        if !platforms.is_empty() {
            return platforms;
        }
    }

    if kind == MediaKind::Tv {
        return platforms_from_networks(body.networks.as_deref().unwrap_or(&[]));
    }

    Vec::new()
}

fn platforms_from_providers(providers: &[WatchProvider]) -> Vec<MediaPlatform> {
    let mut out = Vec::new();
    for provider in providers {
        let Some(id) = provider.provider_id.filter(is_positive) else { continue };
        let Some(name) = provider.provider_name.as_deref().filter(|name| !name.trim().is_empty()) else { continue };
        if out.iter().any(|platform: &MediaPlatform| platform.id == id) {
            continue;
        }

        out.push(MediaPlatform {
            id,
            name: name.to_owned(),
            logo_path: normalize_tmdb_path(provider.logo_path.as_deref()),
        });
        if out.len() >= MAX_PLATFORMS {
            break;
        }
    }

    out
}

fn platforms_from_networks(networks: &[BrandRef]) -> Vec<MediaPlatform> {
    let mut out = Vec::new();
    for network in networks {
        let Some(id) = network.id.filter(is_positive) else { continue };
        let Some(name) = network.name.as_deref().filter(|name| !name.trim().is_empty()) else { continue };
        if out.iter().any(|platform: &MediaPlatform| platform.id == id) {
            continue;
        }

        out.push(MediaPlatform {
            id,
            name: name.to_owned(),
            logo_path: normalize_tmdb_path(network.logo_path.as_deref()),
        });
        if out.len() >= MAX_PLATFORMS {
            break;
        }
    }

    out
}

fn preferred_regions(language: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(tag) = language.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((_, region)) = tag.split_once(['-', '_']) {
            if region.len() == 2 {
                out.push(region.to_ascii_uppercase());
            }
        } else if tag.len() == 2 {
            out.push(tag.to_ascii_uppercase());
        }
    }
    if !out.iter().any(|code| code == "US") {
        out.push(String::from("US"));
    }
    out
}

fn rating_for_region(row: &ContentRating, region: &str) -> Option<String> {
    row.iso_3166_1.as_deref().filter(|code| code.eq_ignore_ascii_case(region))?;
    nonempty_ref(row.rating.as_deref())
}

fn movie_cert_for_region(row: &ReleaseCountry, region: &str) -> Option<String> {
    row.iso_3166_1.as_deref().filter(|code| code.eq_ignore_ascii_case(region))?;

    row.release_dates.as_ref().and_then(|dates| first_cert(dates))
}

fn first_cert(dates: &[CertDate]) -> Option<String> {
    dates.iter().find_map(|date| nonempty_ref(date.certification.as_deref()))
}

fn pick_runtime(body: &MediaBody) -> Option<u32> {
    body.runtime
        .filter(|mins| *mins > 0)
        .or_else(|| body.episode_run_time.as_ref().and_then(|times| times.iter().copied().find(|mins| *mins > 0)))
        .or_else(|| body.last_episode_to_air.as_ref().and_then(|ep| ep.runtime.filter(|mins| *mins > 0)))
        .or_else(|| body.next_episode_to_air.as_ref().and_then(|ep| ep.runtime.filter(|mins| *mins > 0)))
}

/// A romaji or romanization of the original title, listed for a country the title comes from.
fn pick_romanized(body: &MediaBody) -> Option<String> {
    let origins = body.origin_country.as_deref().unwrap_or(&[]);
    let is_origin = |code: &str| origins.iter().any(|origin| origin.eq_ignore_ascii_case(code));

    let titles = body.alternative_titles.as_ref().and_then(|block| block.results.as_deref()).unwrap_or(&[]);
    let romanized = titles.iter().filter(|alt| is_romanization(alt.kind.as_deref()));
    let mut from_origin = romanized.filter(|alt| alt.iso_3166_1.as_deref().is_some_and(is_origin));

    from_origin.find_map(|alt| nonempty_ref(alt.title.as_deref()))
}

fn is_romanization(kind: Option<&str>) -> bool {
    let Some(kind) = kind else { return false };
    let kind = kind.to_ascii_lowercase();

    kind.contains("romaji") || kind.contains("roman")
}

fn names(iter: impl Iterator<Item = String>) -> Vec<String> {
    iter.filter(|s| !s.is_empty()).collect()
}

pub(crate) fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.trim().is_empty())
}

fn nonempty_ref(value: Option<&str>) -> Option<String> {
    value.filter(|s| !s.trim().is_empty()).map(str::to_owned)
}

fn credit_person(raw: CreditRaw, source: CreditSource) -> Option<CreditPerson> {
    let id = raw.id.filter(is_positive)?;
    let name = raw.name.filter(|n| !n.is_empty())?;
    let role = match source {
        CreditSource::Crew => raw.job.unwrap_or_default(),
        CreditSource::Cast => raw.character.unwrap_or_default(),
    };

    Some(CreditPerson { id: TmdbId::new(id), name, role, profile_path: nonempty(raw.profile_path) })
}

fn trailers_from(videos: Vec<VideoRaw>) -> Vec<Trailer> {
    let mut out = Vec::new();
    for video in videos {
        if video.site.as_deref() != Some("YouTube") {
            continue;
        }

        let kind = video.kind.as_deref().unwrap_or("");
        if kind != "Trailer" && kind != "Teaser" {
            continue;
        }

        let Some(key) = video.key.filter(|k| !k.is_empty()) else {
            continue;
        };

        let name = video.name.filter(|n| !n.is_empty()).unwrap_or_else(|| String::from(kind));
        out.push(Trailer { name, youtube_key: key });
    }
    out
}

pub(crate) fn person_from_body(body: PersonBody) -> Result<PersonDetails, Error> {
    let Some(id) = body.id.filter(is_positive) else {
        return Err(Error::IncompletePayload);
    };

    let name = body.name.filter(|n| !n.is_empty()).ok_or(Error::IncompletePayload)?;
    let credits_raw = body.combined_credits.unwrap_or(CombinedCredits { cast: None, crew: None });

    let mut combined = credits_raw.cast.unwrap_or_default();
    combined.extend(credits_raw.crew.unwrap_or_default());
    Ok(PersonDetails {
        id: TmdbId::new(id),
        name,
        biography: nonempty(body.biography),
        birthday: nonempty(body.birthday),
        place_of_birth: nonempty(body.place_of_birth),
        profile_path: nonempty(body.profile_path),
        credits: catalog_items_from(combined, None, MAX_PERSON_CREDITS),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details_dto::{MediaBody, PersonBody, TranslationData, VideoRaw};

    #[test]
    fn parses_youtube_trailers_only() {
        let videos = vec![
            VideoRaw {
                name: Some(String::from("Official")),
                key: Some(String::from("abc")),
                site: Some(String::from("YouTube")),
                kind: Some(String::from("Trailer")),
            },
            VideoRaw {
                name: Some(String::from("Vimeo")),
                key: Some(String::from("no")),
                site: Some(String::from("Vimeo")),
                kind: Some(String::from("Trailer")),
            },
        ];
        let trailers = trailers_from(videos);
        assert_eq!(trailers.len(), 1);
        assert_eq!(trailers[0].watch_url(), "https://www.youtube.com/watch?v=abc");
    }

    #[test]
    fn movie_json_maps_to_details() {
        let json = r#"{
            "id": 42,
            "title": "Dune",
            "original_title": "Dune: Part One",
            "original_language": "en",
            "overview": "Sand.",
            "release_date": "2021-10-22",
            "status": "Released",
            "runtime": 155,
            "vote_average": 8.1,
            "budget": 165000000,
            "poster_path": "/x.jpg",
            "genres": [{"id": 878, "name": "Sci-Fi"}],
            "production_countries": [{"name": "United States"}],
            "credits": {
                "cast": [{"id": 1, "name": "Tim", "character": "Paul", "order": 0}],
                "crew": [{"id": 2, "name": "Denis", "job": "Director"}]
            },
            "videos": {"results": [{"name": "Official", "key": "abc", "site": "YouTube", "type": "Trailer"}]},
            "recommendations": {"results": [{"id": 9, "title": "Other", "media_type": "movie"}]},
            "similar": {"results": []},
            "belongs_to_collection": {"id": 77},
            "release_dates": {"results": [
                {"iso_3166_1": "US", "release_dates": [{"certification": "PG-13"}]}
            ]}
        }"#;

        let body = match serde_json::from_str::<MediaBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let (details, collection_id) = match media_from_body(body, MediaKind::Movie, None) {
            Ok(value) => value,
            Err(error) => panic!("{error}"),
        };

        assert_eq!(details.id.get(), 42);
        assert_eq!(details.title, "Dune");
        assert_eq!(details.original_title.as_deref(), Some("Dune: Part One"));
        assert_eq!(details.original_language.as_deref(), Some("en"));
        assert_eq!(details.genre_ids, vec![878]);
        assert_eq!(details.year, Some(2021));
        assert_eq!(details.runtime_minutes, Some(155));
        assert_eq!(details.certification.as_deref(), Some("13+"));
        assert_eq!(details.released.as_deref(), Some("2021-10-22"));
        assert_eq!(details.status.as_deref(), Some("Released"));
        assert_eq!(details.directors.len(), 1);
        assert_eq!(details.cast[0].role, "Paul");
        assert_eq!(details.trailers.len(), 1);
        assert_eq!(details.recommendations.len(), 1);
        assert_eq!(collection_id, Some(77));
    }

    #[test]
    fn watch_providers_prefer_viewer_region_then_us() {
        let json = r#"{
            "id": 42,
            "title": "Dune",
            "watch/providers": {"results": {
                "RU": {"rent": [{"provider_id": 2, "provider_name": "Apple TV", "logo_path": "/apple.png"}]},
                "US": {"flatrate": [
                    {"provider_id": 8, "provider_name": "Netflix", "logo_path": "/netflix.png"},
                    {"provider_id": 8, "provider_name": "Netflix", "logo_path": "/netflix.png"},
                    {"provider_id": 119, "provider_name": "Prime Video", "logo_path": "/prime.png"}
                ]}
            }}
        }"#;

        let body = match serde_json::from_str::<MediaBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let (details, _) = match media_from_body(body, MediaKind::Movie, Some("ru-RU")) {
            Ok(value) => value,
            Err(error) => panic!("{error}"),
        };

        let names: Vec<&str> = details.platforms.iter().map(|platform| platform.name.as_str()).collect();
        assert_eq!(names, vec!["Netflix", "Prime Video"]);
        assert_eq!(details.platforms[0].logo_path.as_deref(), Some("/netflix.png"));
    }

    #[test]
    fn tv_platforms_fall_back_to_networks() {
        let json = r#"{
            "id": 1399,
            "name": "Game of Thrones",
            "networks": [{"id": 49, "name": "HBO", "logo_path": "/hbo.png"}],
            "watch/providers": {"results": {}}
        }"#;

        let body = match serde_json::from_str::<MediaBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let (details, _) = match media_from_body(body, MediaKind::Tv, Some("ru-RU")) {
            Ok(value) => value,
            Err(error) => panic!("{error}"),
        };

        let names: Vec<&str> = details.platforms.iter().map(|platform| platform.name.as_str()).collect();
        assert_eq!(names, vec!["HBO"]);
        assert_eq!(details.platforms[0].id, 49);
    }

    #[test]
    fn tv_runtime_falls_back_to_last_episode() {
        let json = r#"{
            "id": 1396,
            "name": "Breaking Bad",
            "episode_run_time": [],
            "last_episode_to_air": {"runtime": 47},
            "number_of_seasons": 5,
            "number_of_episodes": 62,
            "content_ratings": {"results": [
                {"iso_3166_1": "US", "rating": "TV-MA"}
            ]},
            "genres": []
        }"#;

        let body = match serde_json::from_str::<MediaBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let (details, _) = match media_from_body(body, MediaKind::Tv, None) {
            Ok(value) => value,
            Err(error) => panic!("{error}"),
        };

        assert_eq!(details.runtime_minutes, Some(47));
        assert_eq!(details.number_of_seasons, Some(5));
        assert_eq!(details.number_of_episodes, Some(62));
        assert_eq!(details.certification.as_deref(), Some("17+"));
    }

    #[test]
    fn certification_prefers_ui_region_then_us() {
        let json = r#"{
            "id": 1,
            "title": "X",
            "release_dates": {"results": [
                {"iso_3166_1": "US", "release_dates": [{"certification": "PG-13"}]},
                {"iso_3166_1": "RU", "release_dates": [{"certification": "16+"}]}
            ]}
        }"#;

        let parse = || match serde_json::from_str::<MediaBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let ru = match media_from_body(parse(), MediaKind::Movie, Some("ru")) {
            Ok((details, _)) => details,
            Err(error) => panic!("{error}"),
        };

        assert_eq!(ru.certification.as_deref(), Some("16+"));
        let us = match media_from_body(parse(), MediaKind::Movie, Some("en-US")) {
            Ok((details, _)) => details,
            Err(error) => panic!("{error}"),
        };
        assert_eq!(us.certification.as_deref(), Some("13+"));
    }

    #[test]
    fn person_json_skips_person_credits() {
        let json = r#"{
            "id": 5,
            "name": "Denis",
            "biography": "Director.",
            "combined_credits": {
                "cast": [{"id": 1, "title": "Dune", "media_type": "movie"}],
                "crew": [{"id": 2, "name": "Someone", "media_type": "person"}]
            }
        }"#;

        let body = match serde_json::from_str::<PersonBody>(json) {
            Ok(body) => body,
            Err(error) => panic!("{error}"),
        };

        let details = match person_from_body(body) {
            Ok(value) => value,
            Err(error) => panic!("{error}"),
        };

        assert_eq!(details.credits.len(), 1);
        assert_eq!(details.credits[0].title, "Dune");
    }

    fn translation(language: &str, region: &str, overview: Option<&str>) -> TranslationRaw {
        TranslationRaw {
            iso_639_1: Some(String::from(language)),
            iso_3166_1: Some(String::from(region)),
            data: Some(TranslationData { overview: overview.map(str::to_owned) }),
        }
    }

    #[test]
    fn empty_overview_falls_back_to_the_original_or_english_translation() {
        let translations = vec![translation("ru", "RU", Some("   ")), translation("en", "US", Some("Sand."))];

        let overview = overview_from_translations(&translations, Some("ru-RU"), Some("en"));

        assert_eq!(overview.as_deref(), Some("Sand."));
    }

    #[test]
    fn overview_prefers_the_requested_language_with_its_region() {
        let translations = vec![
            translation("ru", "BY", Some("Пясок.")),
            translation("ru", "RU", Some("Песок.")),
            translation("uk", "UA", Some("Пісок.")),
            translation("ja", "JP", Some("砂。")),
        ];

        let exact = overview_from_translations(&translations, Some("ru-RU"), Some("ja"));
        assert_eq!(exact.as_deref(), Some("Песок."));

        let same_language = overview_from_translations(&translations, Some("ru-UA"), Some("ja"));
        assert_eq!(same_language.as_deref(), Some("Пясок."));

        let original = overview_from_translations(&translations, Some("de-DE"), Some("ja"));
        assert_eq!(original.as_deref(), Some("砂。"));
    }

    #[test]
    fn overview_uses_english_then_any_non_empty_translation() {
        let with_original = vec![translation("fr", "FR", Some("Sable.")), translation("en", "US", Some("Sand."))];
        let original = overview_from_translations(&with_original, Some("de-DE"), Some("fr"));
        assert_eq!(original.as_deref(), Some("Sable."));

        let english = overview_from_translations(&with_original, Some("de-DE"), Some("ja"));
        assert_eq!(english.as_deref(), Some("Sand."));

        let only_other = vec![translation("fr", "FR", Some("Sable.")), translation("en", "US", Some(""))];
        let any = overview_from_translations(&only_other, Some("de-DE"), Some("en"));
        assert_eq!(any.as_deref(), Some("Sable."));

        let empty = vec![translation("ru", "RU", Some("")), translation("en", "US", None)];
        assert_eq!(overview_from_translations(&empty, Some("ru-RU"), Some("en")), None);
        assert_eq!(overview_from_translations(&[], Some("ru-RU"), Some("en")), None);
    }
}
