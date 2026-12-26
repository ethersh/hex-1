//! Cutting a long clip at its quietest points.

/// How far back from a window's end a cut may land (5 s at 16 kHz).
const QUIET_SEARCH_SAMPLES: usize = 5 * 16_000;
/// How long a stretch is measured for quiet (100 ms).
const QUIET_SPAN_SAMPLES: usize = 1_600;

/// Where a window is cut into the next one: the middle of the quietest 100 ms
/// in its last five seconds (or its last half, when that is shorter), never
/// its first sample. `samples` must hold at least `max_samples`, and only
/// those are read, so a streaming reader can cut before it has read the rest
/// of the clip.
pub(crate) fn quiet_cut(samples: &[f32], max_samples: usize) -> usize {
    let max_samples = max_samples.max(1);
    let search = QUIET_SEARCH_SAMPLES.min(max_samples / 2).max(1);
    let span = QUIET_SPAN_SAMPLES.min(search);
    let quiet =
        max_samples - search + quietest_span(&samples[max_samples - search..max_samples], span);
    quiet.max(1)
}

/// The midpoint of the quietest `span` samples, the latest one on a tie.
fn quietest_span(samples: &[f32], span: usize) -> usize {
    if samples.is_empty() {
        return 0;
    }
    let span = span.clamp(1, samples.len());

    let sample_energy = |sample: f32| f64::from(sample) * f64::from(sample);
    let mut energy = samples[..span]
        .iter()
        .copied()
        .map(sample_energy)
        .sum::<f64>();
    let mut quietest = energy;
    let mut quietest_start = 0;
    for next in 1..=samples.len() - span {
        let leaving = sample_energy(samples[next - 1]);
        let entering = sample_energy(samples[next + span - 1]);
        energy += entering - leaving;
        // Ties keep the latest span.
        if energy <= quietest {
            quietest = energy;
            quietest_start = next;
        }
    }
    quietest_start + span / 2
}
