use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{anyhow, bail};
use avatar_cache::{Auth, Downloader, Hop};
use forge::ForgeKind;
use gpui::{
    App, Asset, Global, Image, ImageCacheError, ImageFormat, ImageSource, RenderImage,
    SharedString, SharedUri, SvgRenderer,
};

use crate::settings_store::settings;

const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_SIDE: u32 = 16_384;
const SHOWN_SIDE: u32 = 2_048;
const MAX_SVG_SIDE: f64 = 4_096.;
const MAX_SVG_AREA: f64 = 4_000_000.;
const SESSION_BUDGET: u64 = 256 * 1024 * 1024;
const SVG_DRAWN_BYTES_PER_PX: f64 = 16.;

static DECODED: AtomicU64 = AtomicU64::new(0);
static NEXT_BASE: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static SOURCES: RefCell<HashMap<(u64, SharedUri), ImageSource>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Default)]
pub struct ImageBase(Option<Arc<ForgeImages>>);

struct ForgeImages {
    id: u64,
    kind: ForgeKind,
    base_url: String,
    project: String,
}

impl ImageBase {
    pub fn forge(kind: ForgeKind, base_url: &str, project: &str) -> Self {
        Self(Some(Arc::new(ForgeImages {
            id: NEXT_BASE.fetch_add(1, Ordering::Relaxed),
            kind,
            base_url: base_url.to_string(),
            project: project.to_string(),
        })))
    }

    fn id(&self) -> u64 {
        self.0.as_ref().map_or(0, |forge| forge.id)
    }

    fn resolve(&self, src: &str) -> Option<String> {
        match &self.0 {
            Some(forge) => forge::image_url(forge.kind, &forge.base_url, &forge.project, src),
            None => {
                let src = src.trim();
                let lower = src.get(..8).unwrap_or(src).to_ascii_lowercase();
                (lower.starts_with("https://") || lower.starts_with("http://"))
                    .then(|| src.to_string())
            }
        }
    }
}

struct RemoteImages {
    downloader: Option<Arc<Downloader>>,
}

impl Global for RemoteImages {}

pub fn init(cx: &mut App) {
    let downloader = Downloader::new()
        .inspect_err(|err| log::warn!("comment images: {err}"))
        .ok()
        .map(Arc::new);
    cx.set_global(RemoteImages { downloader });
}

pub fn source(base: &ImageBase, uri: &SharedUri) -> ImageSource {
    let key = (base.id(), uri.clone());
    if let Some(found) = SOURCES.with(|sources| sources.borrow().get(&key).cloned()) {
        return found;
    }
    let made = match base.resolve(uri) {
        Some(url) => {
            let url = SharedString::from(url);
            ImageSource::Custom(Arc::new(move |window, cx| {
                window.use_asset::<RemoteImage>(&url, cx)
            }))
        }
        None => ImageSource::Custom(Arc::new(|_, _| {
            Some(Err(ImageCacheError::Asset(
                "unsupported image address".into(),
            )))
        })),
    };
    SOURCES.with(|sources| sources.borrow_mut().insert(key, made.clone()));
    made
}

fn forge_bases(cx: &App) -> Vec<(ForgeKind, String)> {
    let current = settings(cx);
    [ForgeKind::GitLab, ForgeKind::GitHub]
        .into_iter()
        .filter(|kind| current.forge_configured(*kind))
        .map(|kind| (kind, current.forge_url(kind)))
        .collect()
}

fn auth_for(url: &str, cx: &App) -> Option<Auth> {
    let current = settings(cx);
    forge_bases(cx).into_iter().find_map(|(kind, base)| {
        if !forge::image_token_allowed(kind, &base, url) {
            return None;
        }
        let token = current.forge_token(kind);
        match kind {
            ForgeKind::GitLab => Auth::gitlab(&base, token),
            ForgeKind::GitHub => Auth::github(&base, token),
        }
    })
}

enum RemoteImage {}

impl Asset for RemoteImage {
    type Source = SharedString;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        url: SharedString,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let downloader = cx
            .try_global::<RemoteImages>()
            .and_then(|images| images.downloader.clone());
        let auth = auth_for(&url, cx);
        let bases: Vec<String> = forge_bases(cx).into_iter().map(|(_, base)| base).collect();
        let svg = cx.svg_renderer();
        async move {
            let failed = |err: anyhow::Error| {
                log::debug!("comment image {url}: {err:#}");
                ImageCacheError::Other(Arc::new(err))
            };
            if DECODED.load(Ordering::Relaxed) >= SESSION_BUDGET {
                return Err(failed(anyhow!("the session's image memory is used up")));
            }
            let downloader = downloader.ok_or_else(|| failed(anyhow!("no HTTP client")))?;
            let address = url.to_string();
            let bytes = net_runtime::spawn(async move {
                let first = Cell::new(true);
                downloader
                    .fetch_guarded(&address, auth.as_ref(), MAX_BYTES, move |hop| {
                        let first = first.replace(false);
                        if !forge::image_host_allowed(hop, &bases) {
                            Hop::Refuse
                        } else if first {
                            Hop::Token
                        } else {
                            Hop::Plain
                        }
                    })
                    .await
            })
            .await
            .map_err(|err| failed(err.into()))?;
            let (image, reservation) = decode(bytes, svg).map_err(failed)?;
            let size = (0..image.frame_count())
                .map(|frame| {
                    let size = image.size(frame);
                    u64::from(size.width.0.unsigned_abs())
                        * u64::from(size.height.0.unsigned_abs())
                        * 4
                })
                .sum::<u64>();
            reservation.settle(size);
            Ok(image)
        }
    }
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let start = text.iter().position(|b| !b.is_ascii_whitespace());
    text.starts_with(&[0x1f, 0x8b]) || start.is_some_and(|ix| text[ix] == b'<')
}

struct Reservation(u64);

impl Reservation {
    fn take(bytes: u64) -> anyhow::Result<Self> {
        let before = DECODED.fetch_add(bytes, Ordering::Relaxed);
        if before.saturating_add(bytes) > SESSION_BUDGET {
            DECODED.fetch_sub(bytes, Ordering::Relaxed);
            bail!("the session's image memory is used up");
        }
        Ok(Self(bytes))
    }

    fn settle(mut self, actual: u64) {
        let reserved = std::mem::take(&mut self.0);
        if actual >= reserved {
            DECODED.fetch_add(actual - reserved, Ordering::Relaxed);
        } else {
            DECODED.fetch_sub(reserved - actual, Ordering::Relaxed);
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        DECODED.fetch_sub(self.0, Ordering::Relaxed);
    }
}

fn decode(bytes: Vec<u8>, svg: SvgRenderer) -> anyhow::Result<(Arc<RenderImage>, Reservation)> {
    if looks_like_svg(&bytes) {
        let checked = review_core::check_svg(bytes, MAX_BYTES as u64, MAX_PIXELS)?;
        if review_core::svg_canvas(&checked).is_none() {
            bail!("the SVG declares no width, height or viewBox to check its size by");
        }
        let size = usvg::Tree::from_data(&checked, &usvg::Options::default())
            .map_err(|err| anyhow!("the SVG does not parse: {err}"))?
            .size();
        let (width, height) = (f64::from(size.width()), f64::from(size.height()));
        if width > MAX_SVG_SIDE || height > MAX_SVG_SIDE || width * height > MAX_SVG_AREA {
            bail!("the SVG canvas is {width}×{height}, too large to draw");
        }
        let reservation = Reservation::take((width * height * SVG_DRAWN_BYTES_PER_PX) as u64)?;
        let image = Image::from_bytes(ImageFormat::Svg, checked).to_image_data(svg)?;
        return Ok((image, reservation));
    }
    let reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let format = reader
        .format()
        .ok_or_else(|| anyhow!("not a known image format"))?;
    let (width, height) = reader.into_dimensions()?;
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        bail!("the image is {width}×{height}, too large to decode");
    }
    let reservation = Reservation::take(u64::from(width) * u64::from(height) * 4)?;
    let passed = match format {
        image::ImageFormat::Png => Some(ImageFormat::Png),
        image::ImageFormat::Jpeg => Some(ImageFormat::Jpeg),
        image::ImageFormat::Bmp => Some(ImageFormat::Bmp),
        image::ImageFormat::Tiff => Some(ImageFormat::Tiff),
        image::ImageFormat::Ico => Some(ImageFormat::Ico),
        image::ImageFormat::Gif | image::ImageFormat::WebP => None,
        other => bail!("{other:?} images are not shown"),
    };
    let (format, bytes) = match passed {
        Some(format) if width.max(height) <= SHOWN_SIDE => (format, bytes),
        _ => (ImageFormat::Png, shrunk_png(&bytes)?),
    };
    let image = Image::from_bytes(format, bytes).to_image_data(svg)?;
    Ok((image, reservation))
}

fn shrunk_png(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut picture = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .decode()?;
    if picture.width().max(picture.height()) > SHOWN_SIDE {
        picture = picture.resize(
            SHOWN_SIDE,
            SHOWN_SIDE,
            image::imageops::FilterType::Triangle,
        );
    }
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}
