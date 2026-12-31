//! TMDB pages, home rows and shelves, read through the local cache.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use cinebox_core::{
    CacheKey, CatalogItem, HOME_FAST_TTL, HOME_SLOW_TTL, HomeCatalog, HomeRow, HomeRowId, KIND_CONFIG, KIND_HOME,
    KIND_MEDIA, KIND_PERSON, MediaDetails, MediaKind, PersonDetails, RECENT_ROW_LIMIT, Section, Store, TmdbId,
    language_key, media_cache_id, person_cache_id, poster_paths,
};
use cinebox_tmdb::{
    BrandLogos, DiscoverQuery, SectionRow, ShelfId, ShelfRow, fetch_brand_logos, fetch_catalog_page,
    fetch_discover_page, fetch_home, fetch_media, fetch_person, fetch_search_page, fetch_section, section_rows,
};
use tracing::warn;

use super::{JobError, TmdbCtx};

const BRAND_LOGOS_CACHE_ID: &str = "filter-brands-2";
const BRAND_LOGOS_TTL: Duration = Duration::from_hours(168);

pub(crate) async fn load_catalog_page(
    tmdb: TmdbCtx,
    id: ShelfId,
    page: u32,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_catalog_page(tmdb.api()?, id, page, language, &tmdb.net).await;

    Ok(tmdb.note(fetched)?)
}

pub(crate) async fn load_discover_page(
    tmdb: TmdbCtx,
    query: DiscoverQuery,
    page: u32,
    watched: Option<HashSet<(MediaKind, TmdbId)>>,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let mut fetched = tmdb.note(fetch_discover_page(tmdb.api()?, &query, page, language, &tmdb.net).await)?;

    if let Some(watched) = watched {
        hide_watched(&mut fetched.items, &watched);
    }

    Ok(fetched)
}

fn hide_watched(items: &mut Vec<CatalogItem>, watched: &HashSet<(MediaKind, TmdbId)>) {
    items.retain(|item| !watched.contains(&(item.kind, item.id)));
}

/// Logos for the discover filter presets, cached for a week.
pub(crate) async fn load_brand_logos(tmdb: TmdbCtx, db: Option<Arc<Store>>) -> Result<BrandLogos, JobError> {
    let key = CacheKey { language: "", kind: KIND_CONFIG, id: BRAND_LOGOS_CACHE_ID };
    if let Some(db) = db.as_deref() {
        let cached = db.get_json::<BrandLogos>(key).await.ok().flatten().filter(|hit| hit.is_fresh(BRAND_LOGOS_TTL));
        if let Some(hit) = cached {
            return Ok(hit.value);
        }
    }

    let logos = tmdb.note(fetch_brand_logos(tmdb.api()?, &tmdb.net).await)?;
    if let Some(db) = &db {
        let paths = logos.logo_paths();
        if let Err(error) = db.put_json(key, &logos, &paths).await {
            warn!(%error, "failed to persist brand logos");
        }
    }

    Ok(logos)
}

/// Section hub from disk. `fresh` is true when every remote shelf is within its TTL.
pub(crate) async fn cached_section(
    db: Arc<Store>,
    language: String,
    section: Section,
) -> Option<(Vec<ShelfRow>, bool)> {
    let mut rows = Vec::new();
    let mut fresh = true;
    let mut any = false;

    for row in section_rows(section) {
        let id = ShelfId::Section(section, *row);
        if *row == SectionRow::RecentlyWatched {
            rows.push(recent_in_section(&db, section).await);
            continue;
        }

        let cached = db
            .get_json::<ShelfRow>(CacheKey { language: &language, kind: KIND_HOME, id: &id.as_key() })
            .await
            .ok()
            .flatten();

        // Failures were cached by older versions.
        let loaded = cached.filter(|hit| hit.value.error.is_none());
        let Some(hit) = loaded else {
            fresh = false;
            rows.push(ShelfRow::empty(id));
            continue;
        };

        any = true;
        fresh &= hit.is_fresh(section_shelf_ttl(*row));
        rows.push(hit.value);
    }

    any.then_some((rows, fresh))
}

/// `now_playing` is a fast home row, the rest of the section shelves are slow.
fn section_shelf_ttl(row: SectionRow) -> Duration {
    if row == SectionRow::NowPlaying { HOME_FAST_TTL } else { HOME_SLOW_TTL }
}

pub(crate) async fn load_section(
    tmdb: TmdbCtx,
    section: Section,
    db: Option<Arc<Store>>,
) -> Result<Vec<ShelfRow>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_section(tmdb.api()?, section, language, &tmdb.net).await;
    tmdb.note_shelf_errors(fetched.iter().map(|row| row.error.as_deref()));

    let Some(db) = db else {
        return Ok(fetched);
    };

    let lang = language_key(language);
    let mut rows = Vec::with_capacity(fetched.len());
    for row in fetched {
        if row.id == ShelfId::Section(section, SectionRow::RecentlyWatched) {
            rows.push(recent_in_section(&db, section).await);
            continue;
        }

        let key = row.id.as_key();
        if row.error.is_some() {
            rows.push(shelf_instead(&db, lang, row).await);
            continue;
        }

        let paths = poster_paths(&row.items);
        if let Err(error) = db.put_json(CacheKey { language: lang, kind: KIND_HOME, id: &key }, &row, &paths).await {
            warn!(%error, "failed to persist section shelf");
        }

        rows.push(row);
    }

    Ok(rows)
}

/// Like [`home_row_instead`], for a section's shelf.
async fn shelf_instead(db: &Store, lang: &str, failed: ShelfRow) -> ShelfRow {
    let key = failed.id.as_key();
    let error = failed.error.as_deref().unwrap_or_default();
    warn!(shelf = key, error, "section shelf failed to load");

    let cached = db.get_json::<ShelfRow>(CacheKey { language: lang, kind: KIND_HOME, id: &key }).await;
    match cached {
        Ok(Some(hit)) if hit.value.error.is_none() => hit.value,
        _ => failed,
    }
}

async fn recent_in_section(db: &Store, section: Section) -> ShelfRow {
    let id = ShelfId::Section(section, SectionRow::RecentlyWatched);
    match db.recently_watched(RECENT_ROW_LIMIT, Some(section)).await {
        Ok(items) => ShelfRow { id, items, error: None },
        Err(error) => {
            warn!(%error, "failed to load recently watched");
            ShelfRow::empty(id)
        }
    }
}

pub(crate) async fn load_search_page(
    tmdb: TmdbCtx,
    query: String,
    kind: cinebox_tmdb::SearchKind,
    page: u32,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let search = cinebox_tmdb::SearchQuery { text: &query, kind, page };

    let fetched = fetch_search_page(tmdb.api()?, search, language, &tmdb.net).await;

    Ok(tmdb.note(fetched)?)
}

pub(crate) async fn load_home(tmdb: TmdbCtx, db: Option<Arc<Store>>) -> Result<HomeCatalog, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_home(tmdb.api()?, language, &tmdb.net).await;
    tmdb.note_shelf_errors(fetched.rows.iter().map(|row| row.error.as_deref()));

    let Some(db) = db else {
        return Ok(fetched);
    };

    let lang = language_key(language);
    let mut rows = Vec::with_capacity(fetched.rows.len());
    for row in fetched.rows {
        if !row.id.is_remote() && row.id != HomeRowId::RecentlyWatched {
            rows.push(row);
            continue;
        }

        if row.id == HomeRowId::RecentlyWatched {
            match db.recently_watched_row().await {
                Ok(local) => rows.push(local),
                Err(error) => {
                    warn!(%error, "failed to load recently watched");
                    rows.push(HomeRow::empty(HomeRowId::RecentlyWatched));
                }
            }
            continue;
        }

        if row.error.is_some() {
            rows.push(home_row_instead(&db, lang, row).await);
            continue;
        }

        let paths = row.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_HOME, id: row.id.as_key() }, &row, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist home row");
        }

        rows.push(row);
    }

    Ok(HomeCatalog { rows })
}

/// A row that failed to load is never cached, or every start would show the
/// failure as fresh without asking TMDB again. The last row that did load
/// stands in for it.
async fn home_row_instead(db: &Store, lang: &str, failed: HomeRow) -> HomeRow {
    let error = failed.error.as_deref().unwrap_or_default();
    warn!(row = failed.id.as_key(), error, "home row failed to load");

    let cached = db.get_json::<HomeRow>(CacheKey { language: lang, kind: KIND_HOME, id: failed.id.as_key() }).await;

    match cached {
        Ok(Some(hit)) if hit.value.error.is_none() => hit.value,
        _ => failed,
    }
}

pub(crate) async fn load_media(
    tmdb: TmdbCtx,
    kind: MediaKind,
    id: TmdbId,
    db: Option<Arc<Store>>,
) -> Result<Box<MediaDetails>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_media(tmdb.api()?, kind, id, language, &tmdb.net).await;
    let mut details = tmdb.note(fetched)?;

    if let Some(db) = db {
        let lang = language_key(language);
        let cache_id = media_cache_id(kind, id);
        let paths = details.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_MEDIA, id: &cache_id }, &details, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist media details");
        }
    }

    details.apply_typography();
    Ok(Box::new(details))
}

pub(crate) async fn load_person(
    tmdb: TmdbCtx,
    id: TmdbId,
    db: Option<Arc<Store>>,
) -> Result<Box<PersonDetails>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_person(tmdb.api()?, id, language, &tmdb.net).await;
    let mut details = tmdb.note(fetched)?;

    if let Some(db) = db {
        let lang = language_key(language);
        let cache_id = person_cache_id(id);
        let paths = details.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_PERSON, id: &cache_id }, &details, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist person details");
        }
    }

    details.apply_typography();
    Ok(Box::new(details))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: MediaKind, id: u32) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(id),
            kind,
            title: format!("Title {id}"),
            year: None,
            vote: None,
            poster_path: None,
        }
    }

    #[test]
    fn now_playing_shelf_uses_the_fast_ttl() {
        assert_eq!(section_shelf_ttl(SectionRow::NowPlaying), HOME_FAST_TTL);
        assert_eq!(section_shelf_ttl(SectionRow::Popular), HOME_SLOW_TTL);
    }

    #[test]
    fn hide_watched_drops_matching_kind_and_id() {
        let mut items = vec![item(MediaKind::Movie, 1), item(MediaKind::Tv, 1), item(MediaKind::Movie, 2)];
        let watched = HashSet::from([(MediaKind::Movie, TmdbId::new(1)), (MediaKind::Tv, TmdbId::new(1))]);

        hide_watched(&mut items, &watched);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, TmdbId::new(2));
    }
}
