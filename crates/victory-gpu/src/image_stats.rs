//! Pure CPU image statistics of a presented frame - no device, no title input.
//!
//! Portiert aus `bau-neu26` (`crates/victory-gpu/src/image_stats.rs`, 166
//! Zeilen), hier auf **Zeilen** statt auf ein 64x36-Gitter gestellt: die
//! Bildmessung (N5) liest 36 ganze Zeilen der Rueckwand (siehe
//! `crate::image_census`), damit `rosa` feiner als ein Gitterpixel aufgeloest
//! ist (ein Gitterpixel eines 64x36-Gitters waeren 0,043 %, die Vorgabe fuer
//! `rosa` ist 0,003 %).
//!
//! Alles hier ist reine Rechnung auf einem `&[u8]`: dieselbe Funktion dient
//! der eigenen Ruecklesung (36 Zeilen aus dem Kartenpuffer) und einem
//! Ruecklesen, das ohnehin laeuft ([`crate::capture::read_back`], jedes 16.
//! Zeilenband). Keine Sperre, kein Zustand, keine Ausgabe.

/// So viele Zeilen liest die Bildmessung je Frame (ueber die Hoehe verteilt).
pub(crate) const ROWS: usize = 36;

/// Die `i`-te von [`ROWS`] Zeilen der Hoehe `height`: die oberste Zeile zuerst,
/// die unterste zuletzt, dazwischen gleichmaessig verteilt.
pub(crate) fn row_of(i: usize, height: u32) -> u32 {
    let last = u64::from(height.max(1)) - 1;
    ((i as u64 * last) / (ROWS as u64 - 1)) as u32
}

/// Was eine Bildmessung sagt. Alle Werte in der Skala des Bildes: `mean`,
/// `min`, `max` 0..1, die drei Anteile in Prozent, `spread` 0..1.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Numbers {
    /// Mittlere Helligkeit (Luma, 0..1).
    pub(crate) mean: f64,
    /// Kleinste und groesste Helligkeit eines Pixels. Stehen nicht in der
    /// Bildzeile (deren Form ist vorgegeben), sondern fuer Sonden und Tests.
    #[allow(dead_code)]
    pub(crate) min: f64,
    #[allow(dead_code)]
    pub(crate) max: f64,
    /// Anteil der Pixel mit Luma < 0,05 (Prozent).
    pub(crate) black: f64,
    /// Anteil der Pixel mit Luma > 0,95 (Prozent).
    pub(crate) white: f64,
    /// Anteil der rosa/magentafarbenen Pixel (Prozent): Rot **und** Blau
    /// deutlich ueber Gruen (`r > g + 0,25` und `b > g + 0,25`). Das ist die
    /// Farbe, die ein falsch aufgeloester Blau/Rot-Tausch und ein
    /// halbtransparenter Composer hinterlaesst.
    pub(crate) rosa: f64,
    /// Streuung der drei Kanaele (0..1); wie `min`/`max` nicht in der Zeile.
    #[allow(dead_code)]
    pub(crate) spread: f64,
    /// [`d1d3`].
    pub(crate) d1d3: f64,
    /// Pixel, ueber die gerechnet wurde.
    pub(crate) pixels: u64,
}

/// Ein Pixel als (r, g, b), 0..1.
fn rgb(row: &[u8], x: usize, bgra: bool) -> [f64; 3] {
    let p = &row[x * 4..x * 4 + 3];
    if bgra {
        [f64::from(p[2]) / 255.0, f64::from(p[1]) / 255.0, f64::from(p[0]) / 255.0]
    } else {
        [f64::from(p[0]) / 255.0, f64::from(p[1]) / 255.0, f64::from(p[2]) / 255.0]
    }
}

fn luma(c: [f64; 3]) -> f64 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// Misst `width` Pixel je Zeile von `rows` Zeilen, die in `buffer` je
/// `pitch` Bytes auseinander liegen (RowPitch der Platzierung).
///
/// `rows` sind die Zeilen **im Puffer**, nicht im Bild; fuer die Mittelwerte
/// ist das dasselbe.
pub(crate) fn numbers(buffer: &[u8], width: usize, pitch: usize, bgra: bool, rows: &[usize]) -> Numbers {
    let width = width.min(pitch / 4);
    if width == 0 || rows.is_empty() {
        return Numbers::default();
    }
    let mut sum = [0.0; 3];
    let mut squares = [0.0; 3];
    let (mut luma_sum, mut min, mut max) = (0.0, 1.0_f64, 0.0_f64);
    let (mut white, mut black, mut rosa) = (0u64, 0u64, 0u64);
    let mut columns = vec![0.0f64; width];
    let mut gelesen = 0usize;
    for &r in rows {
        let at = r * pitch;
        let Some(row) = buffer.get(at..at + width * 4) else {
            continue;
        };
        gelesen += 1;
        for x in 0..width {
            let c = rgb(row, x, bgra);
            let y = luma(c);
            columns[x] += y;
            luma_sum += y;
            min = min.min(y);
            max = max.max(y);
            white += u64::from(y > 0.95);
            black += u64::from(y < 0.05);
            rosa += u64::from(c[0] > c[1] + 0.25 && c[2] > c[1] + 0.25);
            for k in 0..3 {
                sum[k] += c[k];
                squares[k] += c[k] * c[k];
            }
        }
    }
    let n = (width * gelesen) as f64;
    let count = n.max(1.0);
    let mean = |k: usize| sum[k] / count;
    Numbers {
        mean: luma_sum / count,
        min,
        max,
        black: black as f64 * 100.0 / count,
        white: white as f64 * 100.0 / count,
        rosa: rosa as f64 * 100.0 / count,
        spread: ((0..3).map(|k| (squares[k] / count - mean(k).powi(2)).max(0.0)).sum::<f64>() / 3.0).sqrt(),
        d1d3: d1d3(&columns, gelesen),
        pixels: n as u64,
    }
}

/// `d1/d3` der Spaltenmittel (N5, Vorgabe AUS wie alles hier): `d1` ist der
/// mittlere Betrag der Differenz **benachbarter** Spaltenmittel, `d3`
/// derselbe Abstand von **drei** Spalten.
///
/// Ein Bild ohne Streifen ist bei der Nachbarspalte aehnlicher als bei der
/// dritten (`d1 < d3`, Verhaeltnis unter 1). Ein senkrechtes Muster mit der
/// Periode 3 - die Streifen, die X216/w434 an der Rueckwand gemessen hat -
/// macht die Nachbarspalte *anders* und die dritte wieder gleich
/// (`d1 > d3`, Verhaeltnis ueber 1). Das Verhaeltnis ist einheitenlos und
/// braucht keine Schwelle im Code; die Schwelle steht im Skript
/// (`rx580-bild.sh`) und im ABNAHME.
fn d1d3(columns: &[f64], rows: usize) -> f64 {
    if rows == 0 || columns.len() < 4 {
        return 0.0;
    }
    let mean = columns.iter().sum::<f64>() / columns.len() as f64;
    // Die Spaltenmittel stehen als Summen ueber `rows` Zeilen da.
    let col: Vec<f64> = columns.iter().map(|c| c / rows as f64 - mean).collect();
    let mean_abs = |step: usize| -> f64 {
        let n = col.len() - step;
        if n == 0 {
            return 0.0;
        }
        col.windows(step + 1).map(|w| (w[step] - w[0]).abs()).sum::<f64>() / n as f64
    };
    let (d1, d3) = (mean_abs(1), mean_abs(3));
    if d3 <= 1e-9 { if d1 <= 1e-9 { 0.0 } else { 99.0 } } else { d1 / d3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 8;

    fn frame(pixel: [u8; 3], rows: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(W * 4 * rows);
        for _ in 0..rows {
            for _ in 0..W {
                out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        out
    }

    #[test]
    fn white_black_and_halves() {
        let rows: Vec<usize> = (0..4).collect();
        let w = numbers(&frame([255, 255, 255], 4), W, W * 4, false, &rows);
        assert_eq!((w.white, w.black, w.rosa), (100.0, 0.0, 0.0));
        assert!((w.mean - 1.0).abs() < 1e-9 && w.spread < 1e-6);
        let b = numbers(&frame([0, 0, 0], 4), W, W * 4, false, &rows);
        assert_eq!((b.white, b.black, b.rosa), (0.0, 100.0, 0.0));
        assert!(b.mean.abs() < 1e-9);
        // Halb weiss, halb schwarz: 50/50.
        let mut bytes = frame([0, 0, 0], 4);
        for row in 0..2 {
            for x in 0..W {
                let at = (row * W + x) * 4;
                bytes[at..at + 3].fill(255);
            }
        }
        let s = numbers(&bytes, W, W * 4, false, &rows);
        assert!((s.white - 50.0).abs() < 1e-9 && (s.black - 50.0).abs() < 1e-9);
    }

    #[test]
    fn rosa_needs_red_and_blue_over_green() {
        let rows: Vec<usize> = (0..2).collect();
        assert_eq!(numbers(&frame([255, 0, 255], 2), W, W * 4, false, &rows).rosa, 100.0);
        // Nur Rot ueber Gruen ist kein Rosa.
        assert_eq!(numbers(&frame([255, 0, 0], 2), W, W * 4, false, &rows).rosa, 0.0);
        // Knapp daneben (Abstand 0,24) zaehlt nicht.
        assert_eq!(numbers(&frame([124, 63, 124], 2), W, W * 4, false, &rows).rosa, 0.0);
        assert_eq!(numbers(&frame([130, 60, 130], 2), W, W * 4, false, &rows).rosa, 100.0);
    }

    #[test]
    fn bgra_swaps_red_and_blue() {
        let rows: Vec<usize> = (0..1).collect();
        // BGRA 255,0,0 ist Blau.
        let b = numbers(&frame([255, 0, 0], 1), W, W * 4, true, &rows);
        assert!((b.mean - 0.0722).abs() < 1e-6);
        let r = numbers(&frame([255, 0, 0], 1), W, W * 4, false, &rows);
        assert!((r.mean - 0.2126).abs() < 1e-6);
    }

    #[test]
    fn d1d3_finds_a_three_pixel_pattern() {
        let rows: Vec<usize> = (0..3).collect();
        // Gleichmaessig: keine Streifen, d1 == d3 == 0.
        assert_eq!(numbers(&frame([128, 128, 128], 3), W, W * 4, false, &rows).d1d3, 0.0);
        // Periode 3 (hell, dunkel, mittel, hell, ...): d1 deutlich ueber d3.
        let mut bytes = frame([0, 0, 0], 3);
        let level = [255u8, 40, 130];
        for row in 0..3 {
            for x in 0..W {
                let at = (row * W + x) * 4;
                bytes[at..at + 3].fill(level[x % 3]);
            }
        }
        let gestreift = numbers(&bytes, W, W * 4, false, &rows).d1d3;
        assert!(gestreift > 2.0, "d1d3 {gestreift}");
        // Ein Verlauf (jede Spalte ein wenig anders) hat kein 3er-Muster:
        // d1 < d3, also unter 1.
        let mut bytes = frame([0, 0, 0], 3);
        for row in 0..3 {
            for x in 0..W {
                let at = (row * W + x) * 4;
                bytes[at..at + 3].fill((x * 30) as u8);
            }
        }
        let verlauf = numbers(&bytes, W, W * 4, false, &rows).d1d3;
        assert!(verlauf < 1.0, "d1d3 {verlauf}");
    }

    #[test]
    fn rows_outside_the_buffer_are_skipped() {
        let n = numbers(&frame([255, 255, 255], 2), W, W * 4, false, &[0, 1, 2, 9]);
        assert_eq!(n.pixels, (W * 2) as u64);
        assert!((n.mean - 1.0).abs() < 1e-9);
    }

    #[test]
    fn row_of_covers_the_whole_height() {
        for height in [1u32, 2, 36, 1080, 2160] {
            let mut seen = Vec::new();
            for i in 0..ROWS {
                let y = row_of(i, height);
                assert!(y < height.max(1));
                seen.push(y);
            }
            assert_eq!(seen[0], 0, "die erste Zeile ist die oberste");
            assert_eq!(*seen.last().unwrap(), height - 1);
            assert!(seen.windows(2).all(|w| w[0] <= w[1]));
        }
    }
}
