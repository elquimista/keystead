//! A website's icon for a login's tile, fetched by this device from the login's own site,
//! once, when someone asks for it; the login then keeps it, encrypted, so nobody fetches it
//! again. Only that site, and any its home page redirects to, learn anything, and only what
//! they would from a visit: no icon service is asked, and the team's server never sees
//! which sites the logins are for.
//!
//! Only https:// is used (or http:// to this computer, for tests), redirects included, with
//! no cookies, and every answer is capped in size. What comes back is decoded with limits
//! and drawn again as a PNG [`TILE_IMAGE_SIZE`] pixels square, so nothing of the site's own
//! file is kept.

use std::io::{Cursor, Read};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use image::imageops::{FilterType, overlay};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use keystead_core::avatars::{AVATAR_SIZE, MAX_AVATAR};
use keystead_core::items::{MAX_TILE_IMAGE, TILE_IMAGE_SIZE};
use url::Url;

use crate::http::{private_connection, tls_config};

/// The most read of a site's page, to find its icons in: they're named near the top.
const MAX_PAGE: u64 = 512 * 1024;
/// The most read of one icon.
const MAX_ICON: u64 = 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
/// An icon smaller than this is too rough to draw on a tile.
const MIN_ICON: u32 = 16;

/// The site a login's URL is for, as tiles go by: its whole host, lowercase, but for a
/// leading "www.", which is the same site. None without a host.
pub fn site_of(url: &str) -> Option<String> {
    let parsed = Url::parse(&with_scheme(url)?).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(
        host.strip_prefix("www.")
            .map_or(host.clone(), str::to_owned),
    )
}

fn with_scheme(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    })
}

/// Fetches the icon of the site `url` is on, from that site and where it redirects: the
/// icons its home page names, the largest first (Apple's touch icons included), then
/// `/apple-touch-icon.png` and `/favicon.ico`. Returns it as a PNG [`TILE_IMAGE_SIZE`]
/// pixels square, at most [`MAX_TILE_IMAGE`] bytes.
///
/// A home page that redirects elsewhere, as gmail.com's goes by mail.google.com to Google's
/// sign-in page, is followed as a browser would. If what it lands on names no icon, the
/// `/favicon.ico` of each site it passed through is tried, nearest the login's own first,
/// so gmail.com gets Gmail's icon rather than the sign-in page's.
///
/// A bare address that gives no icon is tried again with "www.", the same site: some sites,
/// as linkedin.com, answer anything but a browser at their bare address with a page of
/// their own, and serve their real page and icons only at www.
///
/// A subdomain that gives none, as status.example.com often won't, falls back to the
/// domain the site was registered under, example.com, the same way: its owner's main site
/// (see [`main_site_of`]).
pub fn fetch_website_icon(url: &str) -> Result<Vec<u8>> {
    let home = home_page(url)?;
    let host = home.host_str().unwrap_or_default().to_owned();
    let agent = agent();
    // The address, then with "www."; then the main site, then with "www.".
    let mut addresses = vec![home.clone()];
    addresses.extend(with_www(&home));
    if let Some(main) = main_site(&home) {
        let www = with_www(&main);
        addresses.push(main);
        addresses.extend(www);
    }
    for address in &addresses {
        if let Some(icon) = icon_at(&agent, address) {
            return Ok(icon);
        }
    }
    bail!("couldn't get an icon from {host}")
}

/// The domain the site `url` is on was registered under, as the Public Suffix List says,
/// when it's on a subdomain of it: example.com for status.example.com, example.co.uk for
/// shop.example.co.uk. None when it's that domain already (but for "www."), and for a
/// name under a suffix many owners share, as alice.github.io or myapp.herokuapp.com are,
/// an IP address or this computer: nothing above them is the same owner's.
pub fn main_site_of(url: &str) -> Option<String> {
    let home = home_page(url).ok()?;
    main_site(&home)?.host_str().map(str::to_owned)
}

fn main_site(home: &Url) -> Option<Url> {
    let Some(url::Host::Domain(host)) = home.host() else {
        return None;
    };
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return None;
    }
    let registered = psl::domain_str(&host)?;
    if host == registered || host.strip_prefix("www.") == Some(registered) {
        return None;
    }
    let mut main = home.clone();
    main.set_host(Some(registered)).ok()?;
    Some(main)
}

/// The same address with "www." in front of its host, for a domain as registered, such as
/// example.com; None for a subdomain, one with "www." already, an IP address or this
/// computer.
fn with_www(home: &Url) -> Option<Url> {
    let Some(url::Host::Domain(host)) = home.host() else {
        return None;
    };
    let host = host.to_ascii_lowercase();
    if host.starts_with("www.") || host == "localhost" || host.ends_with(".localhost") {
        return None;
    }
    if psl::domain_str(&host) != Some(host.as_str()) {
        return None;
    }
    let mut www = home.clone();
    www.set_host(Some(&format!("www.{host}"))).ok()?;
    Some(www)
}

/// The icon a site's home page at `home` leads to, as [`fetch_website_icon`] says; None if
/// nothing there gives one.
fn icon_at(agent: &ureq::Agent, home: &Url) -> Option<Vec<u8>> {
    let home = home.clone();
    let mut visited = Vec::new();
    // A page that can't be read still leaves the files every site keeps to try.
    let (page_url, page) = match get(agent, home.clone(), MAX_PAGE, &mut visited) {
        Ok((page_url, page, _)) => (page_url, page),
        // If the initial origin couldn't be reached at the transport layer before any
        // redirect (DNS failure, refused socket, connect timeout), retrying fallback paths on
        // the exact same dead origin only multiplies timeout stalls.
        Err(error)
            if visited.is_empty()
                && matches!(
                    error.downcast_ref::<ureq::Error>(),
                    Some(ureq::Error::Transport(_))
                ) =>
        {
            return None;
        }
        Err(_) => (home.clone(), Vec::new()),
    };
    let mut candidates = icon_links(&String::from_utf8_lossy(&page), &page_url);
    // Largest first; an Apple touch icon is 180 pixels when it doesn't say.
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.size));
    // The files a site keeps, at its own address and where it landed if that's the same
    // site (www.example.com for example.com).
    let mut own = vec![home.clone()];
    if page_url.origin() != home.origin() && site_of(page_url.as_str()) == site_of(home.as_str()) {
        own.push(page_url.clone());
    }
    for fallback in ["/apple-touch-icon.png", "/favicon.ico"] {
        for base in &own {
            if let Ok(url) = base.join(fallback) {
                candidates.push(Candidate { url, size: 0 });
            }
        }
    }
    // Each site the home page's redirects went by, and the one it landed on: only its
    // favicon.ico, the one file every site keeps for itself, as a touch icon is often its
    // parent's (mail.google.com's is Google's).
    for passed in visited.iter().chain([&page_url]) {
        if let Ok(url) = passed.join("/favicon.ico") {
            candidates.push(Candidate { url, size: 0 });
        }
    }
    let mut tried = Vec::new();
    for candidate in candidates {
        if tried.contains(&candidate.url) {
            continue;
        }
        tried.push(candidate.url.clone());
        let Ok((_, bytes, true)) = get(agent, candidate.url, MAX_ICON, &mut Vec::new()) else {
            continue;
        };
        if let Ok(png) = tile_png(&bytes) {
            return Some(png);
        }
    }
    None
}

/// The site's home page: its host's root over https://, or http:// to this computer.
fn home_page(url: &str) -> Result<Url> {
    let mut parsed = Url::parse(&with_scheme(url).context("the login has no URL")?)
        .context("the login's URL isn't a web address")?;
    if parsed.host_str().is_none() {
        bail!("the login's URL has no host");
    }
    if parsed.scheme() != "https"
        && !(parsed.scheme() == "http" && private_connection(parsed.as_str()))
    {
        parsed
            .set_scheme("https")
            .map_err(|()| anyhow::anyhow!("the login's URL isn't a web address"))?;
    }
    parsed.set_path("/");
    parsed.set_query(None);
    parsed.set_fragment(None);
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    Ok(parsed)
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && private_connection(url.as_str()))
}

/// An agent that follows no redirects on its own (see [`get`]) and keeps no cookies.
fn agent() -> ureq::Agent {
    let mut agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .redirects(0)
        .user_agent("Keystead");
    if let Some(tls) = tls_config() {
        agent = agent.tls_config(tls);
    }
    agent.build()
}

/// GETs `url`, following redirects only to https:// (or http:// to this computer), and
/// reads at most `limit` bytes. Returns where it ended up, what it read, and whether that's
/// all of it. Each address it was sent on from is added to `visited`, even if it fails.
fn get(
    agent: &ureq::Agent,
    mut url: Url,
    limit: u64,
    visited: &mut Vec<Url>,
) -> Result<(Url, Vec<u8>, bool)> {
    for _ in 0..=MAX_REDIRECTS {
        if !allowed(&url) {
            bail!("only https:// is used for icons");
        }
        let response = match agent.request_url("GET", &url).call() {
            Ok(response) => response,
            Err(ureq::Error::Status(code, response)) if (300..400).contains(&code) => response,
            Err(error) => return Err(error.into()),
        };
        if (300..400).contains(&response.status()) {
            let location = response
                .header("Location")
                .context("a redirect with nowhere to go")?;
            let next = url.join(location)?;
            visited.push(std::mem::replace(&mut url, next));
            continue;
        }
        let mut body = Vec::new();
        response
            .into_reader()
            .take(limit + 1)
            .read_to_end(&mut body)?;
        let whole = body.len() as u64 <= limit;
        body.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        return Ok((url, body, whole));
    }
    bail!("too many redirects")
}

/// An icon a page names, and the size it says it is (0 when it doesn't).
struct Candidate {
    url: Url,
    size: u32,
}

/// The icons a page's `<link>` tags name: `icon`, `shortcut icon`, `apple-touch-icon`; not
/// SVG ones, which aren't drawn here, nor Safari's one-colour `mask-icon`.
fn icon_links(page: &str, base: &Url) -> Vec<Candidate> {
    let head_end = page
        .as_bytes()
        .windows(7)
        .position(|window| window.eq_ignore_ascii_case(b"</head>"))
        .map_or(page.len(), |pos| pos + 7);
    let page = &page[..head_end];
    let lower = page.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<link") {
        let start = from + start;
        let Some(length) = lower[start..].find('>') else {
            break;
        };
        let tag = &page[start..start + length];
        from = start + length;
        let attributes = attributes(tag);
        let value = |name: &str| {
            attributes
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let rel = value("rel").unwrap_or_default().to_ascii_lowercase();
        let rels: Vec<&str> = rel.split_whitespace().collect();
        let touch = rels.iter().any(|rel| rel.starts_with("apple-touch-icon"));
        if !touch && !rels.contains(&"icon") {
            continue;
        }
        let Some(href) = value("href").filter(|href| !href.trim().is_empty()) else {
            continue;
        };
        let svg = value("type").is_some_and(|kind| kind.contains("svg"))
            || href
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .ends_with(".svg");
        if svg || href.trim_start().starts_with("data:") {
            continue;
        }
        let declared = value("sizes")
            .and_then(|sizes| {
                sizes
                    .split_whitespace()
                    .filter_map(|size| size.split(['x', 'X']).next()?.parse::<u32>().ok())
                    .max()
            })
            .unwrap_or(0);
        let size = if declared == 0 && touch {
            180
        } else {
            declared
        };
        if let Ok(url) = base.join(href.trim()) {
            found.push(Candidate { url, size });
        }
    }
    found
}

/// A tag's attributes, names lowercased: `name="value"`, `name='value'` or `name=value`.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let chars: Vec<char> = tag.chars().collect();
    let mut i = 0;
    // Past "<link".
    while i < chars.len() && !chars[i].is_whitespace() {
        i += 1;
    }
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
            i += 1;
        }
        let name_start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' && chars[i] != '/' {
            i += 1;
        }
        let name: String = chars[name_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            i += 1;
            continue;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != quote {
                    i += 1;
                }
                value = chars[start..i].iter().collect();
                i += 1;
            } else {
                let start = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                value = chars[start..i].iter().collect();
            }
        }
        found.push((name, value));
    }
    found
}

/// A website's icon, or any picture someone puts on a tile, as a tile keeps it: decoded
/// with limits, fitted into a square of [`TILE_IMAGE_SIZE`] pixels on a clear background,
/// and written as a PNG. Nothing of the original file is kept.
pub fn tile_png(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().context("not an image this can read")?;
    if image.width() < MIN_ICON || image.height() < MIN_ICON {
        bail!("too small to draw");
    }
    let fitted = image
        .resize(TILE_IMAGE_SIZE, TILE_IMAGE_SIZE, FilterType::CatmullRom)
        .to_rgba8();
    let mut square = RgbaImage::new(TILE_IMAGE_SIZE, TILE_IMAGE_SIZE);
    let x = i64::from((TILE_IMAGE_SIZE - fitted.width()) / 2);
    let y = i64::from((TILE_IMAGE_SIZE - fitted.height()) / 2);
    overlay(&mut square, &fitted, x, y);
    let mut png = Vec::new();
    square.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
    if png.len() > MAX_TILE_IMAGE {
        bail!("too big to keep");
    }
    Ok(png)
}

/// A picture someone chose for themselves, as everyone sees it beside their name: decoded
/// with limits, its middle cropped square, as a person's picture is drawn round, and drawn
/// again [`AVATAR_SIZE`] pixels square as a PNG. Nothing of the original file is kept.
pub fn avatar_png(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().context("not a picture this can read")?;
    let side = image.width().min(image.height());
    if side < MIN_ICON {
        bail!("too small to draw");
    }
    let square = image.crop_imm(
        (image.width() - side) / 2,
        (image.height() - side) / 2,
        side,
        side,
    );
    let drawn = square
        .resize_exact(AVATAR_SIZE, AVATAR_SIZE, FilterType::Lanczos3)
        .to_rgba8();
    let mut png = Vec::new();
    drawn.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
    if png.len() > MAX_AVATAR {
        bail!("too big to keep");
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_persons_picture_is_its_middle_drawn_square() {
        // A wide picture: red in its middle, blue at its sides.
        let mut wide = RgbaImage::new(300, 100);
        for (x, _, pixel) in wide.enumerate_pixels_mut() {
            *pixel = if (100..200).contains(&x) {
                image::Rgba([220, 30, 30, 255])
            } else {
                image::Rgba([30, 30, 220, 255])
            };
        }
        let mut bytes = Vec::new();
        wide.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        let png = avatar_png(&bytes).unwrap();
        let drawn = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(drawn.dimensions(), (AVATAR_SIZE, AVATAR_SIZE));
        assert_eq!(drawn.get_pixel(2, 64).0[0..3], [220, 30, 30]);
        assert!(avatar_png(b"not a picture").is_err());
    }

    #[test]
    fn a_bare_address_is_tried_again_with_www() {
        let www = |url: &str| with_www(&Url::parse(url).unwrap()).map(String::from);
        assert_eq!(
            www("https://linkedin.com/").as_deref(),
            Some("https://www.linkedin.com/")
        );
        assert_eq!(
            www("https://example.co.uk/").as_deref(),
            Some("https://www.example.co.uk/")
        );
        assert_eq!(www("https://www.linkedin.com/"), None);
        // A subdomain isn't bare: its main site is tried instead.
        assert_eq!(www("https://status.example.com/"), None);
        assert_eq!(www("https://127.0.0.1:8080/"), None);
        assert_eq!(www("http://localhost:8080/"), None);
        assert_eq!(www("http://app.localhost/"), None);
    }

    #[test]
    fn a_subdomain_falls_back_to_the_domain_it_was_registered_under() {
        let main = |url: &str| main_site_of(url);
        assert_eq!(main("status.example.com").as_deref(), Some("example.com"));
        assert_eq!(
            main("https://jenkins.ci.internal.example.com/job/1").as_deref(),
            Some("example.com")
        );
        assert_eq!(main("shop.example.co.uk").as_deref(), Some("example.co.uk"));
        // Already the main site.
        assert_eq!(main("example.com"), None);
        assert_eq!(main("https://www.example.com/login"), None);
        assert_eq!(main("example.co.uk"), None);
        // Under a suffix many owners share: nothing above is theirs.
        assert_eq!(main("alice.github.io"), None);
        assert_eq!(main("myapp.herokuapp.com"), None);
        // Nothing to fall back to.
        assert_eq!(main("http://127.0.0.1:8080"), None);
        assert_eq!(main("http://localhost:8080"), None);
        assert_eq!(main("http://app.localhost"), None);
        assert_eq!(main("intranet"), None);
    }

    #[test]
    fn a_site_is_its_whole_host_but_for_www() {
        assert_eq!(
            site_of("https://www.GitHub.com/login").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            site_of("accounts.google.com").as_deref(),
            Some("accounts.google.com")
        );
        assert_eq!(
            site_of("https://www2.example.com").as_deref(),
            Some("www2.example.com")
        );
        assert_eq!(site_of("  "), None);
    }

    #[test]
    fn a_pages_icons_are_found_largest_first_but_not_svg() {
        let base = Url::parse("https://example.com/").unwrap();
        let page = r#"<html><head>
            <link rel="icon" href="/favicon-32.png" sizes="32x32">
            <LINK REL='apple-touch-icon' HREF='/touch.png'>
            <link rel="icon" type="image/svg+xml" href="/logo.svg">
            <link rel="mask-icon" href="/mask.svg">
            <link rel=stylesheet href=/site.css>
            <link rel="shortcut icon" href="https://cdn.example.com/x.ico?v=2">
        </head></html>"#;
        let found: Vec<(String, u32)> = icon_links(page, &base)
            .into_iter()
            .map(|candidate| (candidate.url.to_string(), candidate.size))
            .collect();
        assert_eq!(
            found,
            [
                ("https://example.com/favicon-32.png".to_owned(), 32),
                ("https://example.com/touch.png".to_owned(), 180),
                ("https://cdn.example.com/x.ico?v=2".to_owned(), 0),
            ]
        );
    }

    #[test]
    fn an_icon_is_drawn_again_as_a_small_square_png() {
        // A 100 by 50 red image, as a site might have.
        let mut wide = RgbaImage::new(100, 50);
        for pixel in wide.pixels_mut() {
            *pixel = image::Rgba([255, 0, 0, 255]);
        }
        let mut source = Vec::new();
        wide.write_to(&mut Cursor::new(&mut source), ImageFormat::Png)
            .unwrap();
        let png = tile_png(&source).unwrap();
        let back = image::load_from_memory(&png).unwrap();
        assert_eq!(
            (back.width(), back.height()),
            (TILE_IMAGE_SIZE, TILE_IMAGE_SIZE)
        );
        // Fitted, not stretched: clear above and below.
        assert_eq!(back.to_rgba8().get_pixel(32, 2)[3], 0);
        assert_eq!(back.to_rgba8().get_pixel(32, 32)[0], 255);
        assert!(tile_png(b"not an image").is_err());
        let tiny = RgbaImage::new(8, 8);
        let mut small = Vec::new();
        tiny.write_to(&mut Cursor::new(&mut small), ImageFormat::Png)
            .unwrap();
        assert!(tile_png(&small).is_err());
    }
}
