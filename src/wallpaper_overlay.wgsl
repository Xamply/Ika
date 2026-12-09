fn wallpaper_overlay(background: vec3<f32>) -> vec3<f32> {
    // Overlay blend, in display color like the rest of the launcher chrome.
    // The wallpaper keeps its color and detail through the overlay.
    let tint = vec3(0.94, 0.97, 1.0);
    let shadows = 2.0 * background * tint;
    let lights = 1.0 - 2.0 * (1.0 - background) * (1.0 - tint);
    let overlay = select(shadows, lights, background >= vec3(0.5));
    // Keep the silhouette readable over near-black details, where pure
    // Overlay would be invisible. Bright colors still come from the wallpaper.
    return overlay + (1.0 - overlay) * vec3(0.05, 0.06, 0.085);
}

