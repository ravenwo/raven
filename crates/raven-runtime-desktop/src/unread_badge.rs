use raven_hook::image::Image;
use raven_sigs::locate;

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    let patch = match crate::located::UNREAD_BADGE.get(ix) {
        Ok(patch) => patch,
        Err(err) => {
            log::warn!("desktop unread badge: {err}, counts still ignore the setting");
            return;
        }
    };
    match unsafe { locate::apply_all(image, &[patch], true) } {
        Ok(()) => log::info!(
            "desktop unread badge: patched the count override at {:#x}",
            patch.site
        ),
        Err(err) => log::warn!("desktop unread badge: patch failed: {err}"),
    }
}
