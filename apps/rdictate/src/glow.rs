//! The light that follows the voice while recording: how loud the voice is, how
//! it looked over the last half second, and the picture of it. Pure; `overlay.rs`
//! puts the picture on the screen. The idea is Omarchy's: each word rises in the
//! middle and runs out to both sides.

/// How many steps a second the light moves in.
pub const STEPS: u32 = 60;
/// The loudness kept, newest first: about half a second.
const KEPT: usize = 32;
/// Sound under this many decibels is no sound: a microphone that sends zeros.
const NOTHING: f32 = -70.0;
/// The room's noise before anything is known of it. Speech often starts with the
/// key, so the first sound heard cannot be taken for the room.
const QUIET_ROOM: f32 = -50.0;
/// How far above the room's noise a sound has to be to count as the voice.
const ABOVE_ROOM: f32 = 8.0;
/// From the quietest sound shown to the loudest lately, in decibels.
const SPAN: f32 = 19.0;
/// Seconds the light takes to come up, and to go once the key is let go.
const COMES: f32 = 0.15;
const GOES: f32 = 0.26;
/// Pixels from one of the light's colours to the next and back.
const COLOURS_WIDE: f32 = 600.0;

/// The voice's loudness from 0 to 1, whatever the microphone's own volume: 0 is
/// the room, 1 the loudest syllable lately.
#[derive(Debug)]
struct Voice {
    level: f32,
    room: f32,
    loudest: f32,
}

impl Voice {
    fn new() -> Self {
        Voice { level: 0.0, room: QUIET_ROOM, loudest: NOTHING }
    }

    /// Takes the loudest sample (0 to 1) of the last moment.
    fn hear(&mut self, peak: f32) {
        let sound = 20.0 * peak.max(1e-6).log10();
        if sound < NOTHING {
            self.level *= 0.7;
            return;
        }
        // The room drops to a quieter sound at once and rises to a louder one
        // slowly, so a fan is soon part of it and a sentence is not.
        self.room = sound.min(self.room + (sound - self.room) * 0.0015);
        self.loudest = sound.max(self.loudest - 0.04);
        let from = (self.room + ABOVE_ROOM).max(self.loudest - SPAN);
        let heard = ((sound - from) / SPAN).clamp(0.0, 1.0);
        self.level = heard.max(self.level + (heard - self.level) * 0.55);
    }
}

/// The light, moved a step at a time and painted as often as it is shown.
#[derive(Debug)]
pub struct Glow {
    voice: Voice,
    past: [f32; KEPT],
    steps: u32,
    /// Steps since the key was let go.
    leaving: Option<u32>,
}

impl Glow {
    pub fn new() -> Self {
        Glow { voice: Voice::new(), past: [0.0; KEPT], steps: 0, leaving: None }
    }

    /// One step on. `peak` is the loudest sample since the last one, or `None`
    /// when the microphone has sent nothing new yet.
    pub fn step(&mut self, peak: Option<f32>) {
        self.steps += 1;
        if let Some(leaving) = &mut self.leaving {
            *leaving += 1;
        }
        if let Some(peak) = peak {
            self.voice.hear(peak);
        }
        let newest = self.past[0];
        let speed = if self.voice.level > newest { 0.6 } else { 0.25 };
        self.past.rotate_right(1);
        self.past[0] = newest + (self.voice.level - newest) * speed;
    }

    /// The key was let go: the light goes over the next steps.
    pub fn leave(&mut self) {
        self.leaving.get_or_insert(0);
    }

    pub fn is_gone(&self) -> bool {
        self.leaving.is_some_and(|steps| seconds(steps) >= GOES)
    }

    /// How much of the light there is, coming and going.
    fn strength(&self) -> f32 {
        let came = (seconds(self.steps) / COMES).min(1.0);
        let left = self.leaving.map_or(1.0, |steps| (1.0 - seconds(steps) / GOES).max(0.0));
        came * left
    }

    /// The loudness kept, each moment softened by those beside it: a word starts
    /// and ends within a step or two, which would show as corners in the light.
    fn softened(&self) -> [f32; KEPT] {
        const SHARES: [f32; 5] = [0.1, 0.2, 0.4, 0.2, 0.1];
        std::array::from_fn(|index| {
            let beside = SHARES.iter().enumerate().map(|(step, share)| {
                // The other half of the light is the same, so the middle's
                // neighbours on both sides are the next moments.
                let moment = (index + step).abs_diff(2).min(KEPT - 1);
                self.past[moment] * share
            });
            beside.sum()
        })
    }

    /// The light in `wide` by `high` pixels, its foot on the last row, as Wayland
    /// takes it: blue, green, red and alpha, the colours already multiplied by the
    /// alpha. It drifts between the two `colours` (0xRRGGBB) along its width.
    pub fn paint(&self, wide: usize, high: usize, colours: [u32; 2], picture: &mut Vec<u8>) {
        picture.clear();
        picture.resize(wide * high * 4, 0);
        let strength = self.strength();
        let past = self.softened();
        for column in 0..wide {
            let x = (column as f32 + 0.5) * 2.0 / wide as f32 - 1.0;
            let taper = 1.0 - x * x;
            let reach = high as f32 * (0.03 + 0.34 * heard(&past, x.abs())) * taper + 1.0;
            let along = column as f32 / COLOURS_WIDE * std::f32::consts::TAU;
            let between = 0.5 + 0.5 * (along - seconds(self.steps)).sin();
            let colour = mix(colours, between);
            // Each row up is the same part dimmer than the one under it.
            let dimmer = (-1.0 / reach).exp();
            let mut light = 0.9 * taper * strength;
            for up in 0..high {
                // Too dim to show, and so is all above it.
                if light < 0.5 / 255.0 {
                    break;
                }
                // Gone by the top row, so the picture's edge never shows.
                let under_the_top = ((high - 1 - up) as f32 / (high as f32 * 0.3)).min(1.0);
                let alpha = light * under_the_top;
                let pixel = ((high - 1 - up) * wide + column) * 4;
                for (part, value) in [colour[2], colour[1], colour[0], 255.0].into_iter().enumerate() {
                    picture[pixel + part] = (value * alpha + 0.5) as u8;
                }
                light *= dimmer;
            }
        }
    }
}

/// The loudness shown at `out`, 0 in the middle and 1 at either end: further out
/// is longer ago.
fn heard(past: &[f32; KEPT], out: f32) -> f32 {
    let at = out.clamp(0.0, 1.0) * (KEPT - 1) as f32;
    let index = at as usize;
    let (now, next) = (past[index], past[(index + 1).min(KEPT - 1)]);
    now + (next - now) * at.fract()
}

fn seconds(steps: u32) -> f32 {
    steps as f32 / STEPS as f32
}

/// Red, green and blue, 0 to 255, `part` of the way from one colour to the other.
fn mix([from, to]: [u32; 2], part: f32) -> [f32; 3] {
    [16, 8, 0].map(|shift| {
        let [from, to] = [from, to].map(|colour| (colour >> shift & 0xff) as f32);
        from + (to - from) * part
    })
}

/// The light's two colours: the desktop's accent, and the accent halfway to the
/// text's.
pub fn colours(accent: u32, text: u32) -> [u32; 2] {
    let [red, green, blue] = mix([accent, text], 0.5).map(|part| part.round() as u32);
    [accent, red << 16 | green << 8 | blue]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: usize = 200;
    const HIGH: usize = 88;

    /// How high the light reaches in a column: its rows at least a tenth lit.
    fn height(glow: &Glow, column: usize) -> usize {
        let mut picture = Vec::new();
        glow.paint(WIDE, HIGH, [0xffffff; 2], &mut picture);
        (0..HIGH).filter(|row| picture[(row * WIDE + column) * 4 + 3] >= 26).count()
    }

    fn after(seconds: f32, peak: f32) -> Glow {
        let mut glow = Glow::new();
        (0..(seconds * STEPS as f32) as u32).for_each(|_| glow.step(Some(peak)));
        glow
    }

    #[test]
    fn silence_draws_nothing_but_a_faint_line() {
        let glow = after(1.0, 0.0);
        assert!((1..=12).contains(&height(&glow, WIDE / 2)), "{} rows", height(&glow, WIDE / 2));
    }

    #[test]
    fn a_voice_lifts_the_light_and_a_quiet_one_too() {
        let silent = height(&after(1.0, 0.0), WIDE / 2);
        for peak in [0.5, 0.02] {
            let lit = height(&after(1.0, peak), WIDE / 2);
            assert!(lit > silent * 2, "{lit} rows at {peak}, {silent} in silence");
        }
    }

    #[test]
    fn a_word_starts_in_the_middle_and_runs_out() {
        let mut glow = after(1.0, 0.001);
        (0..6).for_each(|_| glow.step(Some(0.4)));
        assert!(heard(&glow.past, 0.0) > 0.6 && heard(&glow.past, 0.9) < 0.1, "{:?}", glow.past);
        (0..20).for_each(|_| glow.step(Some(0.001)));
        assert!(heard(&glow.past, 0.7) > heard(&glow.past, 0.0) + 0.3, "{:?}", glow.past);
    }

    #[test]
    fn steady_noise_sinks_to_nothing() {
        assert!(heard(&after(60.0, 0.03).past, 0.0) < 0.05);
    }

    #[test]
    fn nothing_new_from_the_microphone_is_not_silence() {
        let mut glow = after(1.0, 0.4);
        let loud = glow.voice.level;
        glow.step(None);
        assert_eq!(glow.voice.level, loud);
    }

    #[test]
    fn the_light_comes_up_and_goes_once_let_go() {
        let mut glow = after(1.0, 0.4);
        assert!(glow.strength() == 1.0 && !glow.is_gone());
        glow.leave();
        let steps = (0..STEPS).take_while(|_| {
            glow.step(None);
            !glow.is_gone()
        });
        assert!(steps.count() < 20);
        assert_eq!(height(&glow, WIDE / 2), 0);
    }

    #[test]
    fn the_picture_ends_dark_at_its_top_and_sides_and_no_colour_outshines_its_alpha() {
        let mut picture = Vec::new();
        after(1.0, 0.9).paint(WIDE, HIGH, [0x87ceff, 0xffffff], &mut picture);
        assert_eq!(picture.len(), WIDE * HIGH * 4);
        assert!(picture[..WIDE * 4].iter().all(|&part| part == 0));
        assert!((0..HIGH).all(|row| picture[row * WIDE * 4 + 3] < 10));
        assert!(picture.as_chunks::<4>().0.iter().all(|pixel| pixel[..3].iter().all(|&part| part <= pixel[3])));
    }

    #[test]
    fn the_colours_are_the_accent_and_a_paler_one() {
        assert_eq!(colours(0x000000, 0x204060), [0x000000, 0x102030]);
    }
}
