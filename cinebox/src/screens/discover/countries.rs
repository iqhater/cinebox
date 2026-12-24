//! Countries offered by the discover filter, keyed by TMDB's ISO 3166-1 codes.

/// Codes offered in the filter, sorted by English name.
pub(super) const ALL: &[&str] = &[
    "DZ", "AR", "AM", "AU", "AT", "AZ", "BD", "BY", "BE", "BO", "BR", "BG", "KH", "CA", "CL", "CN", "CO", "CR", "HR",
    "CU", "CZ", "DK", "DO", "EC", "EG", "EE", "ET", "FI", "FR", "GE", "DE", "GH", "GR", "HK", "HU", "IS", "IN", "ID",
    "IR", "IQ", "IE", "IL", "IT", "JM", "JP", "KZ", "KE", "LV", "LB", "LT", "MY", "MX", "MD", "MN", "MA", "MM", "NP",
    "NL", "NZ", "NG", "NO", "PK", "PE", "PH", "PL", "PT", "PR", "RO", "RU", "SA", "RS", "SG", "SK", "SI", "ZA", "KR",
    "ES", "LK", "SE", "CH", "TW", "TH", "TN", "TR", "UA", "AE", "GB", "US", "UY", "UZ", "VE", "VN",
];

/// Every code TMDB uses (`/configuration/countries`), including historic ones.
/// Exclude mode sends the codes left after removing the picked countries.
pub(super) const ALL_TMDB: &[&str] = &[
    "AD", "AE", "AF", "AG", "AI", "AL", "AM", "AN", "AO", "AQ", "AR", "AS", "AT", "AU", "AW", "AZ", "BA", "BB", "BD",
    "BE", "BF", "BG", "BH", "BI", "BJ", "BM", "BN", "BO", "BR", "BS", "BT", "BU", "BV", "BW", "BY", "BZ", "CA", "CC",
    "CD", "CF", "CG", "CH", "CI", "CK", "CL", "CM", "CN", "CO", "CR", "CS", "CU", "CV", "CX", "CY", "CZ", "DE", "DJ",
    "DK", "DM", "DO", "DZ", "EC", "EE", "EG", "EH", "ER", "ES", "ET", "FI", "FJ", "FK", "FM", "FO", "FR", "GA", "GB",
    "GD", "GE", "GF", "GH", "GI", "GL", "GM", "GN", "GP", "GQ", "GR", "GS", "GT", "GU", "GW", "GY", "HK", "HM", "HN",
    "HR", "HT", "HU", "ID", "IE", "IL", "IN", "IO", "IQ", "IR", "IS", "IT", "JM", "JO", "JP", "KE", "KG", "KH", "KI",
    "KM", "KN", "KP", "KR", "KW", "KY", "KZ", "LA", "LB", "LC", "LI", "LK", "LR", "LS", "LT", "LU", "LV", "LY", "MA",
    "MC", "MD", "ME", "MG", "MH", "MK", "ML", "MM", "MN", "MO", "MP", "MQ", "MR", "MS", "MT", "MU", "MV", "MW", "MX",
    "MY", "MZ", "NA", "NC", "NE", "NF", "NG", "NI", "NL", "NO", "NP", "NR", "NU", "NZ", "OM", "PA", "PE", "PF", "PG",
    "PH", "PK", "PL", "PM", "PN", "PR", "PS", "PT", "PW", "PY", "QA", "RE", "RO", "RS", "RU", "RW", "SA", "SB", "SC",
    "SD", "SE", "SG", "SH", "SI", "SJ", "SK", "SL", "SM", "SN", "SO", "SR", "SS", "ST", "SU", "SV", "SY", "SZ", "TC",
    "TD", "TF", "TG", "TH", "TJ", "TK", "TL", "TM", "TN", "TO", "TP", "TR", "TT", "TV", "TW", "TZ", "UA", "UG", "UM",
    "US", "UY", "UZ", "VA", "VC", "VE", "VG", "VI", "VN", "VU", "WF", "WS", "XC", "XG", "XI", "XK", "YE", "YT", "YU",
    "ZA", "ZM", "ZR", "ZW",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_iso_alpha2() {
        let mut seen = ALL.to_vec();
        seen.sort_unstable();
        seen.dedup();

        assert_eq!(ALL.len(), seen.len());
        assert!(ALL.iter().all(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())));
    }

    #[test]
    fn offered_codes_are_part_of_tmdb_codes() {
        assert_eq!(ALL_TMDB.len(), 251);
        assert!(ALL.iter().all(|code| ALL_TMDB.contains(code)));
    }

    #[test]
    fn tmdb_codes_are_unique_iso_alpha2() {
        let mut seen = ALL_TMDB.to_vec();
        seen.sort_unstable();
        seen.dedup();

        assert_eq!(ALL_TMDB.len(), seen.len());
        assert!(ALL_TMDB.iter().all(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())));
    }

    #[test]
    fn every_code_has_a_name_in_each_locale() {
        let _guard = crate::i18n::lock_locale();

        for locale in ["en", "ru", "uk"] {
            rust_i18n::set_locale(locale);
            for code in ALL {
                let name = crate::i18n::country_name(code);
                assert!(!name.is_empty(), "empty {locale} name for {code}");
                assert_ne!(name, format!("country.{}", code.to_ascii_lowercase()), "missing {locale} name for {code}");
            }
        }

        rust_i18n::set_locale("en");
    }
}
