//! Styles, fonts and pictures for our pages, built into the program.

use crate::db::hash;
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use std::sync::LazyLock;

const FILES: [(&str, &str, &[u8]); 8] = [
    (
        "style.css",
        "text/css; charset=utf-8",
        include_bytes!("web/style.css"),
    ),
    (
        "copy.js",
        "text/javascript; charset=utf-8",
        include_bytes!("web/copy.js"),
    ),
    (
        "dash.js",
        "text/javascript; charset=utf-8",
        include_bytes!("web/dash.js"),
    ),
    ("mark.svg", "image/svg+xml", include_bytes!("web/mark.svg")),
    (
        "icon.svg",
        "image/svg+xml",
        include_bytes!("../assets/icon.svg"),
    ),
    (
        "banner.png",
        "image/png",
        include_bytes!("../assets/banner.png"),
    ),
    (
        "instrument-sans.woff2",
        "font/woff2",
        include_bytes!("web/instrument-sans.woff2"),
    ),
    (
        "dm-mono.woff2",
        "font/woff2",
        include_bytes!("web/dm-mono.woff2"),
    ),
];

/// Changes with the files, so that browsers never mix an old style with a new page.
pub static VERSION: LazyLock<String> = LazyLock::new(|| {
    let all = [
        include_str!("web/style.css"),
        include_str!("web/copy.js"),
        include_str!("web/dash.js"),
    ]
    .concat();
    hash(&all)[..8].to_owned()
});

pub async fn file(Path(name): Path<String>) -> Response {
    let Some((_, kind, content)) = FILES.iter().find(|(file, ..)| *file == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, *kind),
            (header::CACHE_CONTROL, "public, max-age=604800"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        *content,
    )
        .into_response()
}
