// Генератор иконки приложения (используется и в build.rs, и в самом приложении).
// Скруглённый квадрат с градиентом и тремя столбиками "диаграммы памяти".

pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    let radius = s * 0.24;
    let half = s / 2.0;

    // Столбики: (центр x, верх y) в долях размера, низ общий.
    let bars = [(0.30f32, 0.50f32), (0.50, 0.28), (0.70, 0.40)];
    let bar_w = 0.13 * s;
    let bottom = 0.74 * s;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // SDF скруглённого квадрата
            let qx = (px - half).abs() - (half - radius);
            let qy = (py - half).abs() - (half - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let sdf = outside + qx.max(qy).min(0.0) - radius;
            let a = (0.5 - sdf).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }

            // Градиент: фиолетовый -> синий
            let t = ((px + py) / (2.0 * s)).clamp(0.0, 1.0);
            let mut r = 139.0 + (59.0 - 139.0) * t;
            let mut g = 92.0 + (130.0 - 92.0) * t;
            let mut b = 246.0 + (246.0 - 246.0) * t;

            // Столбики (со сглаживанием по краям)
            let mut cover = 0.0f32;
            for (cx, top) in bars {
                let cx = cx * s;
                let top = top * s;
                let r_bar = bar_w / 2.0;
                // скруглённый прямоугольник столбика
                let bqx = (px - cx).abs() - (r_bar - r_bar);
                let mid_y = (top + bottom) / 2.0;
                let bqy = (py - mid_y).abs() - ((bottom - top) / 2.0 - r_bar);
                let bo = (bqx.max(0.0).powi(2) + bqy.max(0.0).powi(2)).sqrt();
                let bsdf = bo + bqx.max(bqy).min(0.0) - r_bar;
                cover = cover.max((0.5 - bsdf).clamp(0.0, 1.0));
            }
            r += (255.0 - r) * cover;
            g += (255.0 - g) * cover;
            b += (255.0 - b) * cover;

            let i = ((y * size + x) * 4) as usize;
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
            out[i + 3] = (a * 255.0) as u8;
        }
    }
    out
}
