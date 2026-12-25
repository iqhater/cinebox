//! Home-row HTTP and the shared list-endpoint fetcher.

use cinebox_core::{CatalogItem, HomeCatalog, HomeRow, HomeRowId, MediaKind};
use cinebox_net::NetConfig;
use futures_util::future::join_all;
use serde::Deserialize;

use crate::catalog_map::{CatalogListItem, catalog_items_from};
use crate::discover::{Date, DiscoverQuery};
use crate::shelves::{ShelfId, ShelfSource, SourcePage, fetch_source_page};
use crate::{Api, Error, send_json};

pub const MAX_ROW_ITEMS: usize = 20;

/// One TMDB list page for a shelf.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    pub page: u32,
    pub total_pages: u32,
}

#[derive(Debug, Deserialize)]
struct ListResponse {
    page: Option<u32>,
    total_pages: Option<u32>,
    results: Option<Vec<CatalogListItem>>,
}

/// One paged list endpoint such as `movie/popular` or `discover/tv`.
pub(crate) struct ListRequest<'a> {
    pub(crate) path: &'a str,
    pub(crate) params: &'a [(&'static str, String)],
    /// Kind for results without `media_type`.
    pub(crate) kind: Option<MediaKind>,
    pub(crate) exclude_language: Option<&'a str>,
    pub(crate) exclude_countries: &'a [&'static str],
}

pub(crate) fn page_bounds(
    requested: u32,
    page: Option<u32>,
    total_pages: Option<u32>,
    item_count: usize,
) -> (u32, u32) {
    let page = page.unwrap_or(requested).max(1);

    if let Some(total) = total_pages.filter(|n| *n > 0) {
        return (page, total);
    }

    if item_count >= MAX_ROW_ITEMS {
        return (page, page.saturating_add(1));
    }

    (page, page)
}

pub(crate) async fn fetch_list(
    net: &NetConfig,
    api: &Api,
    language: Option<&str>,
    request: &ListRequest<'_>,
    page: u32,
) -> Result<CatalogPage, Error> {
    let url = api.url(request.path);
    let page = page.max(1);
    let page_s = page.to_string();

    let parsed: ListResponse = send_json(net, |client| {
        let mut builder = api
            .get(client, &url)
            .timeout(std::time::Duration::from_secs(20))
            .query(&[("page", page_s.as_str())])
            .query(request.params);

        if let Some(language) = language.filter(|s| !s.is_empty()) {
            builder = builder.query(&[("language", language)]);
        }

        builder
    })
    .await?;

    let raw: Vec<CatalogListItem> =
        parsed.results.unwrap_or_default().into_iter().filter(|item| matches_filters(item, request)).collect();

    let items = catalog_items_from(raw, request.kind, MAX_ROW_ITEMS);
    let (page, total_pages) = page_bounds(page, parsed.page, parsed.total_pages, items.len());

    Ok(CatalogPage { items, page, total_pages })
}

/// Filters TMDB cannot express in the request: excluded languages and excluded origin countries.
fn matches_filters(item: &CatalogListItem, request: &ListRequest<'_>) -> bool {
    let language_ok =
        request.exclude_language.is_none() || item.original_language.as_deref() != request.exclude_language;
    if !language_ok {
        return false;
    }

    if request.exclude_countries.is_empty() {
        return true;
    }

    let origins = item.origin_country.as_deref().unwrap_or(&[]);

    !origins
        .iter()
        .any(|origin| request.exclude_countries.iter().any(|excluded| (*excluded).eq_ignore_ascii_case(origin)))
}

async fn fetch_row(net: &NetConfig, api: &Api, language: Option<&str>, id: HomeRowId, today: Date) -> HomeRow {
    let source = ShelfId::Home(id).source(today);
    let request = SourcePage { source: &source, page: 1, today };
    match fetch_source_page(net, api, language, request).await {
        Ok(page) => HomeRow { id, items: page.items, error: None },
        Err(error) => HomeRow { id, items: Vec::new(), error: Some(error.to_string()) },
    }
}

pub(crate) async fn fetch_home(api: &Api, language: Option<&str>, net: &NetConfig) -> HomeCatalog {
    let today = Date::today();
    let futs = HomeRowId::REMOTE.into_iter().map(|id| fetch_row(net, api, language, id, today));

    let mut rows = Vec::with_capacity(HomeRowId::ALL.len());
    rows.extend(HomeRowId::LOCAL.into_iter().map(HomeRow::empty));
    rows.extend(join_all(futs).await);

    HomeCatalog { rows }
}

pub(crate) async fn fetch_catalog_page(
    api: &Api,
    id: ShelfId,
    page: u32,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<CatalogPage, Error> {
    let today = Date::today();
    let source = id.source(today);
    if source == ShelfSource::Local {
        return Ok(CatalogPage { items: Vec::new(), page: page.max(1), total_pages: 1 });
    }

    fetch_source_page(net, api, language, SourcePage { source: &source, page, today }).await
}

pub(crate) async fn fetch_discover_page(
    api: &Api,
    query: &DiscoverQuery,
    page: u32,
    language: Option<&str>,
    net: &NetConfig,
) -> Result<CatalogPage, Error> {
    let source = ShelfSource::Discover(Box::new(query.clone()));
    let request = SourcePage { source: &source, page, today: Date::today() };

    fetch_source_page(net, api, language, request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bounds_prefers_tmdb_total() {
        assert_eq!(page_bounds(2, Some(2), Some(40), 20), (2, 40));
        assert_eq!(page_bounds(1, None, Some(0), 20), (1, 2));
        assert_eq!(page_bounds(3, None, None, 4), (3, 3));
        assert_eq!(page_bounds(1, None, None, 20), (1, 2));
    }

    fn request<'a>(exclude_language: Option<&'a str>, exclude_countries: &'a [&'static str]) -> ListRequest<'a> {
        ListRequest { path: "discover/tv", params: &[], kind: Some(MediaKind::Tv), exclude_language, exclude_countries }
    }

    fn item(language: Option<&str>, countries: &[&str]) -> CatalogListItem {
        CatalogListItem {
            original_language: language.map(str::to_owned),
            origin_country: Some(countries.iter().map(|code| (*code).to_owned()).collect()),
            ..Default::default()
        }
    }

    #[test]
    fn excludes_titles_in_excluded_language() {
        let request = request(Some("ja"), &[]);

        assert!(!matches_filters(&item(Some("ja"), &["JP"]), &request));
        assert!(matches_filters(&item(Some("en"), &["US"]), &request));
    }

    #[test]
    fn excludes_titles_from_excluded_countries() {
        let request = request(None, &["US"]);

        assert!(!matches_filters(&item(Some("en"), &["US", "GB"]), &request));
        assert!(matches_filters(&item(Some("ko"), &["KR"]), &request));
    }

    #[test]
    fn keeps_titles_without_origin_country() {
        let request = request(None, &["US"]);
        let mut raw = item(Some("en"), &[]);
        raw.origin_country = None;

        assert!(matches_filters(&raw, &request));
    }

    #[test]
    fn country_exclusion_ignores_case() {
        let request = request(None, &["us"]);

        assert!(!matches_filters(&item(Some("en"), &["US"]), &request));
    }
}
