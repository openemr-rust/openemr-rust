//! `GET smart/smart-style` (`AC4.174`): the SMART style object, from
//! OpenEMR's `smart-style_light.json.twig` and `LogoService::getLogo`.

use std::path::Path as FsPath;

use axa::AppContext;
use axa::error::Result;
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse as _, Response};
use serde_json::{Map, Value};

use crate::oauth::{Keys, SITE, served};

/// OpenEMR's light style, every member but the logo.
pub const LIGHT: [(&str, &str); 11] = [
    ("color_background", "#f8f9fa"),
    ("color_error", "#9e2d2d"),
    ("color_highlight", "#69b5ce"),
    ("color_modal_backdrop", "#343a40"),
    ("color_success", "#498e49"),
    ("color_text", "#000"),
    ("dim_border_radius", "6px"),
    ("dim_font_size", "13px"),
    ("dim_spacing_size", "20px"),
    (
        "font_family_body",
        "'Lato','Helvetica',sans-serif,'Apple Color Emoji','Segoe UI Emoji','Segoe UI Symbol','Noto Color Emoji'",
    ),
    (
        "font_family_heading",
        "'Lato','Helvetica',sans-serif,'Apple Color Emoji','Segoe UI Emoji','Segoe UI Symbol','Noto Color Emoji'",
    ),
];

/// Where the primary login logo lives under a site, and in OpenEMR's
/// public images.
const LOGO_DIR: &str = "images/logos/core/login/primary";

/// The primary login logo's web path (`getLogo("core/login/primary")`): a
/// site's `logo.*` wins, with `?t=` its modification time; else
/// OpenEMR's stock logo.
#[must_use]
pub fn primary_logo(site_dir: &FsPath, site: &str) -> String {
    let dir = site_dir.join(LOGO_DIR);
    let mut found: Vec<(String, u64)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.starts_with("logo.").then_some(())?;
            let modified = entry
                .metadata()
                .ok()?
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs();
            Some((name, modified))
        })
        .collect();
    found.sort();
    match found.pop() {
        Some((name, modified)) => format!("/sites/{site}/{LOGO_DIR}/{name}?t={modified}"),
        None => format!("/public/{LOGO_DIR}/logo.png"),
    }
}

/// The style object for a logo URL.
#[must_use]
pub fn style(logo: &str) -> Value {
    let mut object: Map<String, Value> = LIGHT
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Value::String((*v).to_owned())))
        .collect();
    object.insert("logo_primary".into(), Value::String(logo.to_owned()));
    Value::Object(object)
}

/// `GET smart/smart-style`.
///
/// # Errors
///
/// A database failure reading the site's settings.
pub async fn smart_style(
    State(ctx): State<AppContext>,
    Path(site): Path<String>,
    keys: Option<Extension<Keys>>,
) -> Result<Response> {
    let settings = match served(&ctx, &site).await? {
        Ok(settings) => settings,
        Err(refused) => return Ok(refused),
    };
    let path = keys.map_or_else(
        || format!("/public/{LOGO_DIR}/logo.png"),
        |Extension(keys)| primary_logo(keys.site().site_dir(), SITE),
    );
    Ok(Json(style(&format!("{}{path}", settings.site_address))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_logo_wins() {
        let dir = std::env::temp_dir().join(format!("smart-style-{}", std::process::id()));
        assert_eq!(
            primary_logo(&dir, "default"),
            "/public/images/logos/core/login/primary/logo.png"
        );
        std::fs::create_dir_all(dir.join(LOGO_DIR)).expect("dir");
        std::fs::write(dir.join(LOGO_DIR).join("logo.svg"), "<svg/>").expect("logo");
        assert!(
            primary_logo(&dir, "default")
                .starts_with("/sites/default/images/logos/core/login/primary/logo.svg?t=")
        );
        std::fs::remove_dir_all(&dir).expect("clean");
        let object = style("https://emr.example/x.png");
        assert_eq!(object["color_text"], "#000");
        assert_eq!(object["logo_primary"], "https://emr.example/x.png");
        assert_eq!(object.as_object().map(Map::len), Some(12));
    }
}
