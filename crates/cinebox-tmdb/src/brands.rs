//! Streaming platforms and studios offered by the discover filters, plus their TMDB logos.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use cinebox_core::normalize_tmdb_path;
use cinebox_net::NetConfig;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};

use crate::{Api, Error, send_json};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// A streaming platform preset: TMDB's watch provider id for movies and network id for series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Stable key, for names that are localized.
    pub id: &'static str,
    /// Brand name, the same in every locale.
    pub name: &'static str,
    pub provider_id: u32,
    pub network_id: u32,
    /// Region a movie `with_watch_providers` request is sent for; TMDB accepts one per request.
    pub region: &'static str,
}

/// Streaming platforms offered in the discover filter.
pub const PLATFORMS: &[Platform] = &[
    Platform { id: "netflix", name: "Netflix", provider_id: 8, network_id: 213, region: "US" },
    Platform { id: "apple_tv", name: "Apple TV+", provider_id: 350, network_id: 2552, region: "US" },
    Platform { id: "max", name: "Max / HBO", provider_id: 1899, network_id: 49, region: "US" },
    Platform { id: "prime_video", name: "Prime Video", provider_id: 119, network_id: 1024, region: "US" },
    Platform { id: "disney", name: "Disney+", provider_id: 337, network_id: 2739, region: "US" },
    Platform { id: "hulu", name: "Hulu", provider_id: 15, network_id: 453, region: "US" },
    Platform { id: "paramount_plus", name: "Paramount+", provider_id: 531, network_id: 4330, region: "US" },
    Platform { id: "peacock", name: "Peacock", provider_id: 386, network_id: 3353, region: "US" },
    Platform { id: "crunchyroll", name: "Crunchyroll", provider_id: 283, network_id: 1112, region: "US" },
    Platform { id: "starz", name: "Starz", provider_id: 43, network_id: 318, region: "US" },
    Platform { id: "amc_plus", name: "AMC+", provider_id: 526, network_id: 174, region: "US" },
    Platform { id: "youtube_premium", name: "YouTube Premium", provider_id: 188, network_id: 247, region: "US" },
    Platform { id: "kinopoisk", name: "Kinopoisk", provider_id: 117, network_id: 3827, region: "RU" },
    Platform { id: "ivi", name: "Ivi", provider_id: 113, network_id: 3923, region: "RU" },
    Platform { id: "okko", name: "Okko", provider_id: 115, network_id: 3871, region: "RU" },
];

/// A studio preset: TMDB production company ids, any of which matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Studio {
    /// Brand name, the same in every locale.
    pub name: &'static str,
    pub company_ids: &'static [u32],
}

/// Studios offered in the discover filter.
pub const STUDIOS: &[Studio] = &[
    Studio { name: "Marvel Studios", company_ids: &[420] },
    Studio { name: "DC", company_ids: &[9993, 128_064] },
    Studio { name: "Warner Bros.", company_ids: &[174] },
    Studio { name: "Universal", company_ids: &[33] },
    Studio { name: "Paramount", company_ids: &[4] },
    Studio { name: "A24", company_ids: &[41077] },
    Studio { name: "Lionsgate", company_ids: &[1632] },
    Studio { name: "Pixar", company_ids: &[3] },
    Studio { name: "Walt Disney Animation", company_ids: &[6125] },
    Studio { name: "DreamWorks", company_ids: &[521] },
    Studio { name: "Illumination", company_ids: &[6704] },
    Studio { name: "Studio Ghibli", company_ids: &[10342] },
    Studio { name: "MAPPA", company_ids: &[21444] },
    Studio { name: "ufotable", company_ids: &[5887] },
];

/// TMDB `logo_path` values for the platforms and studios above.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandLogos {
    /// TMDB watch provider id → canonical `logo_path`.
    pub providers: HashMap<u32, String>,
    /// TMDB production company id → canonical `logo_path`.
    pub companies: HashMap<u32, String>,
}

impl BrandLogos {
    /// Logo of `platform`, if TMDB lists one.
    #[must_use]
    pub fn platform_logo(&self, platform: Platform) -> Option<&str> {
        self.providers.get(&platform.provider_id).map(String::as_str)
    }

    /// Logo of `studio`, using the first of its company ids that has one.
    #[must_use]
    pub fn studio_logo(&self, studio: Studio) -> Option<&str> {
        studio.company_ids.iter().find_map(|id| self.companies.get(id).map(String::as_str))
    }

    /// Every stored path, for the image cache's reference list.
    #[must_use]
    pub fn logo_paths(&self) -> Vec<String> {
        self.providers.values().chain(self.companies.values()).cloned().collect()
    }
}

#[derive(Deserialize)]
struct ProviderListBody {
    results: Option<Vec<ProviderRaw>>,
}

#[derive(Deserialize)]
struct ProviderRaw {
    provider_id: Option<u32>,
    logo_path: Option<String>,
}

#[derive(Deserialize)]
struct CompanyBody {
    logo_path: Option<String>,
}

/// Provider logos for every platform preset, from TMDB's full movie watch provider list.
async fn fetch_provider_logos(api: &Api, net: &NetConfig) -> Result<HashMap<u32, String>, Error> {
    let url = api.url("watch/providers/movie");
    let body: ProviderListBody = send_json(net, |client| api.get(client, &url).timeout(REQUEST_TIMEOUT)).await?;

    Ok(provider_logos_from(body))
}

fn provider_logos_from(body: ProviderListBody) -> HashMap<u32, String> {
    let wanted: HashSet<u32> = PLATFORMS.iter().map(|platform| platform.provider_id).collect();

    body.results
        .unwrap_or_default()
        .into_iter()
        .filter_map(|provider| {
            let id = provider.provider_id.filter(|id| wanted.contains(id))?;
            let path = normalize_tmdb_path(provider.logo_path.as_deref())?;

            Some((id, path))
        })
        .collect()
}

/// Company logos for every studio preset, fetched in parallel; a missing logo is not an error.
async fn fetch_company_logos(api: &Api, net: &NetConfig) -> HashMap<u32, String> {
    let ids: BTreeSet<u32> = STUDIOS.iter().flat_map(|studio| studio.company_ids.iter().copied()).collect();
    let answers = join_all(ids.into_iter().map(|id| fetch_company_logo(api, net, id))).await;

    answers.into_iter().flatten().collect()
}

async fn fetch_company_logo(api: &Api, net: &NetConfig, id: u32) -> Option<(u32, String)> {
    let url = api.url(&format!("company/{id}"));
    let body: CompanyBody = send_json(net, |client| api.get(client, &url).timeout(REQUEST_TIMEOUT)).await.ok()?;
    let path = normalize_tmdb_path(body.logo_path.as_deref())?;

    Some((id, path))
}

/// Logos for the filter presets: movie watch providers and production companies.
///
/// # Errors
///
/// HTTP failures when the provider list does not answer; company logos are optional.
pub async fn fetch_brand_logos(api: &Api, net: &NetConfig) -> Result<BrandLogos, Error> {
    let (providers, companies) =
        futures_util::future::join(fetch_provider_logos(api, net), fetch_company_logos(api, net)).await;

    Ok(BrandLogos { providers: providers?, companies })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_unique_ids_and_names() {
        let mut provider_ids: Vec<u32> = PLATFORMS.iter().map(|platform| platform.provider_id).collect();
        let mut network_ids: Vec<u32> = PLATFORMS.iter().map(|platform| platform.network_id).collect();
        let mut ids: Vec<&str> = PLATFORMS.iter().map(|platform| platform.id).collect();
        let mut names: Vec<&str> = PLATFORMS.iter().map(|platform| platform.name).collect();

        provider_ids.sort_unstable();
        provider_ids.dedup();
        network_ids.sort_unstable();
        network_ids.dedup();
        ids.sort_unstable();
        ids.dedup();
        names.sort_unstable();
        names.dedup();

        assert_eq!(provider_ids.len(), PLATFORMS.len());
        assert_eq!(network_ids.len(), PLATFORMS.len());
        assert_eq!(ids.len(), PLATFORMS.len());
        assert_eq!(names.len(), PLATFORMS.len());
    }

    #[test]
    fn studio_logo_uses_first_company_with_a_logo() {
        let mut logos = BrandLogos::default();
        logos.companies.insert(128_064, String::from("/dc.png"));

        let dc = match STUDIOS.iter().find(|studio| studio.name == "DC") {
            Some(studio) => *studio,
            None => panic!("DC studio preset"),
        };

        assert_eq!(logos.studio_logo(dc), Some("/dc.png"));
    }

    #[test]
    fn provider_logos_keep_only_presets() {
        let body = ProviderListBody {
            results: Some(vec![
                ProviderRaw { provider_id: Some(8), logo_path: Some(String::from("/netflix.png")) },
                ProviderRaw { provider_id: Some(2), logo_path: Some(String::from("/apple.png")) },
                ProviderRaw { provider_id: Some(117), logo_path: Some(String::from("kinopoisk.png")) },
                ProviderRaw { provider_id: Some(113), logo_path: None },
            ]),
        };

        let logos = provider_logos_from(body);

        assert_eq!(logos.get(&8).map(String::as_str), Some("/netflix.png"));
        assert_eq!(logos.get(&117).map(String::as_str), Some("/kinopoisk.png"));
        assert!(!logos.contains_key(&2));
        assert!(!logos.contains_key(&113));
    }
}
