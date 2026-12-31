//! A record's cover: from the cache folder when it was fetched before, else from
//! its address, kept in the cache for next time (`crates/picture-cache`).

use std::path::Path;
use std::time::Duration;

use image::DynamicImage;

/// Covers are shrunk to this many pixels wide, enough for a card on a
/// screen scaled twice.
pub const WIDTH: u32 = 360;

/// What fetches covers. The program installs rustls' provider first.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into()
}

/// The cover at `url`, from the cache or else fetched, no wider than `WIDTH`.
/// What is fetched is kept only once it has decoded, so an error page answered
/// with a 200 is asked for again next time rather than kept as a broken cover.
pub fn picture(agent: &ureq::Agent, cache: &Path, url: &str) -> Result<DynamicImage, String> {
    if let Some(picture) = picture_cache::read(cache, url) {
        return Ok(picture_cache::shrink(picture, WIDTH));
    }
    let bytes = agent
        .get(url)
        .call()
        .and_then(|mut response| response.body_mut().read_to_vec())
        .map_err(|error| format!("Could not fetch the cover: {error}"))?;
    let picture = image::load_from_memory(&bytes).map_err(|error| format!("Not a picture: {error}"))?;
    picture_cache::keep(cache, url, &bytes);
    Ok(picture_cache::shrink(picture, WIDTH))
}

#[cfg(test)]
mod tests {
    use fake_server::{FakeServer, Reply};
    use picture_cache::path_of;

    use super::*;

    #[test]
    fn an_answer_that_is_not_a_picture_is_not_kept() {
        let cache = tempfile::tempdir().unwrap();
        let server = FakeServer::start(vec![Reply::json(200, serde_json::json!({ "not": "a picture" }))]);
        let url = format!("{}/cover.jpg", server.address());
        assert!(picture(&agent(), cache.path(), &url).is_err());
        assert!(!path_of(cache.path(), &url).exists());
    }
}
