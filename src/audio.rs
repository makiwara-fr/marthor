use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use bevy::prelude::*;

use crate::config::video_audio::AudioSettings;

/// Effets sonores joyeux et non violents du jeu.
#[derive(Debug, Clone, Copy)]
pub enum SoundEffect {
    BlasterPew,
    RifleShot,
    OrcBlasterPew,
    WeaponReloadStart,
    WeaponReloadReady,
    TacticalMagOut,
    TacticalMagIn,
    TacticalBoltRack,
    AdsToggle,
    PaintSplash,
    OrcBoing,
    ConfettiExplosion,
    Jump,
    PlayerBoop,
    WaveFanfare,
    GameOverChime,
}

#[derive(Debug, Clone, Copy)]
struct VolumeState {
    enabled: bool,
    muted: bool,
    master: f32,
    sfx: f32,
    music: f32,
}

impl From<&AudioSettings> for VolumeState {
    fn from(s: &AudioSettings) -> Self {
        Self {
            enabled: s.enabled,
            muted: false,
            master: s.master_volume.clamp(0.0, 1.0),
            sfx: s.sfx_volume.clamp(0.0, 1.0),
            music: s.music_volume.clamp(0.0, 1.0),
        }
    }
}

struct ActiveVoice {
    kind: SoundEffect,
    elapsed: f32,
    duration: f32,
    pitch_scale: f32,
}

struct SharedAudioState {
    volumes: VolumeState,
    voices: Vec<ActiveVoice>,
}

/// Ressource Bevy permettant de déclencher des sons sans aucune dépendance C-header.
#[derive(Resource, Clone)]
pub struct SoundEngine {
    shared: Arc<Mutex<SharedAudioState>>,
    backend_active: Arc<AtomicBool>,
}

impl SoundEngine {
    pub fn start(settings: &AudioSettings) -> Self {
        let shared = Arc::new(Mutex::new(SharedAudioState {
            volumes: VolumeState::from(settings),
            voices: Vec::with_capacity(24),
        }));
        let backend_active = Arc::new(AtomicBool::new(false));

        #[cfg(target_os = "linux")]
        {
            let shared_thread = Arc::clone(&shared);
            let active_flag = Arc::clone(&backend_active);
            std::thread::Builder::new()
                .name("marthor-audio".to_string())
                .spawn(move || {
                    linux_pulse::run_audio_thread(shared_thread, active_flag);
                })
                .ok();
        }

        #[cfg(target_os = "macos")]
        {
            let shared_thread = Arc::clone(&shared);
            let active_flag = Arc::clone(&backend_active);
            std::thread::Builder::new()
                .name("marthor-audio".to_string())
                .spawn(move || {
                    macos_coreaudio::run_audio_thread(shared_thread, active_flag);
                })
                .ok();
        }

        Self {
            shared,
            backend_active,
        }
    }

    pub fn play(&self, effect: SoundEffect) {
        self.play_pitched(effect, 1.0);
    }

    pub fn play_pitched(&self, effect: SoundEffect, pitch_scale: f32) {
        let Ok(mut state) = self.shared.lock() else {
            return;
        };
        if !state.volumes.enabled || state.volumes.muted {
            return;
        }
        let duration = match effect {
            SoundEffect::BlasterPew => 0.16,
            SoundEffect::RifleShot => 0.19,
            SoundEffect::OrcBlasterPew => 0.19,
            SoundEffect::WeaponReloadStart => 0.24,
            SoundEffect::WeaponReloadReady => 0.22,
            SoundEffect::TacticalMagOut => 0.16,
            SoundEffect::TacticalMagIn => 0.14,
            SoundEffect::TacticalBoltRack => 0.18,
            SoundEffect::AdsToggle => 0.09,
            SoundEffect::PaintSplash => 0.14,
            SoundEffect::OrcBoing => 0.24,
            SoundEffect::ConfettiExplosion => 0.52,
            SoundEffect::Jump => 0.18,
            SoundEffect::PlayerBoop => 0.22,
            SoundEffect::WaveFanfare => 0.55,
            SoundEffect::GameOverChime => 0.65,
        };
        if state.voices.len() >= 20 {
            state.voices.remove(0);
        }
        state.voices.push(ActiveVoice {
            kind: effect,
            elapsed: 0.0,
            duration,
            pitch_scale: pitch_scale.clamp(0.75, 1.35),
        });
    }

    pub fn apply_settings(&self, settings: &AudioSettings) {
        if let Ok(mut state) = self.shared.lock() {
            let muted = state.volumes.muted;
            state.volumes = VolumeState::from(settings);
            state.volumes.muted = muted;
        }
    }

    pub fn toggle_mute(&self) -> bool {
        if let Ok(mut state) = self.shared.lock() {
            state.volumes.muted = !state.volumes.muted;
            return state.volumes.muted;
        }
        false
    }

    pub fn is_muted(&self) -> bool {
        self.shared
            .lock()
            .map(|s| !s.volumes.enabled || s.volumes.muted)
            .unwrap_or(true)
    }

    pub fn is_backend_active(&self) -> bool {
        self.backend_active.load(Ordering::Relaxed)
    }
}

fn synth_voice(voice: &ActiveVoice) -> f32 {
    let t = voice.elapsed;
    let progress = (t / voice.duration).clamp(0.0, 1.0);
    let env = (1.0 - progress).powf(1.6);
    let p = voice.pitch_scale;
    let tau = std::f32::consts::TAU;

    match voice.kind {
        SoundEffect::BlasterPew => {
            // Petit "pew-pop" de jouet lumineux et enjoué
            let freq = (980.0 - 540.0 * progress) * p;
            let osc = (tau * freq * t).sin() + 0.35 * (tau * freq * 1.5 * t).sin();
            let pop = (tau * 260.0 * t).sin() * (1.0 - (progress * 3.0).min(1.0));
            (osc * 0.24 + pop * 0.22) * env
        }
        SoundEffect::RifleShot => {
            // Tir sec et percutant du HK416F (impact grave de piston + claquement mécanique de culasse)
            let thump_env = (1.0 - (progress * 2.6).min(1.0)).powf(1.8);
            let thump = (tau * (185.0 - 95.0 * progress) * p * t).sin() * 0.42 * thump_env;
            let crack_env = (1.0 - (progress * 4.2).min(1.0)).powf(2.0);
            let crack = pseudo_noise(t * 6200.0 * p) * 0.34 * crack_env;
            let bolt_click = (tau * 1420.0 * p * t).sin()
                * ((1.0 - ((progress - 0.18).abs() * 14.0).min(1.0)) * 0.14);
            (thump + crack + bolt_click) * env
        }
        SoundEffect::OrcBlasterPew => {
            // Tir du blaster Orc (timbre plus grave et ludique)
            let freq = (560.0 - 290.0 * progress) * p;
            let osc = (tau * freq * t).sin() + 0.4 * (tau * freq * 0.5 * t).sin();
            (osc * 0.20) * env
        }
        SoundEffect::WeaponReloadStart => {
            // Début de rechargement : glissando cristallin ascendant
            let freq = (320.0 + 420.0 * progress) * p;
            ((tau * freq * t).sin() + 0.3 * (tau * freq * 1.5 * t).sin()) * 0.20 * env
        }
        SoundEffect::WeaponReloadReady => {
            // Chargeur enclenché : double clic harmonieux lumineux
            let freq = if progress < 0.45 { 784.0 } else { 1046.5 } * p;
            ((tau * freq * t).sin() + 0.35 * (tau * freq * 2.0 * t).sin()) * 0.22 * env
        }
        SoundEffect::TacticalMagOut => {
            // Déverrouillage métallique et glissement du chargeur STANAG
            let click = (tau * 920.0 * p * t).sin() * (1.0 - (progress * 5.0).min(1.0));
            let slide = pseudo_noise(t * 2800.0) * 0.15 + (tau * (340.0 - 120.0 * progress) * t).sin() * 0.16;
            (click * 0.24 + slide) * env
        }
        SoundEffect::TacticalMagIn => {
            // Insertion franche et verrouillage du chargeur neuf
            let f = if progress < 0.42 { 410.0 } else { 860.0 } * p;
            let body = (tau * f * t).sin() * 0.25 + pseudo_noise(t * 3400.0) * 0.12;
            body * env
        }
        SoundEffect::TacticalBoltRack => {
            // Relâchement de culasse / levier d'armement HK416F (double claquement métallique)
            let snap1 = (1.0 - (progress * 3.5).min(1.0)).max(0.0);
            let snap2 = (1.0 - ((progress - 0.48).abs() * 5.5).min(1.0)).max(0.0);
            let metal = (tau * 1180.0 * p * t).sin() * 0.22 + pseudo_noise(t * 5100.0) * 0.20;
            metal * (snap1 * 0.7 + snap2)
        }
        SoundEffect::AdsToggle => {
            // Léger bruissement d'épaulement tactique
            let rustle = pseudo_noise(t * 1900.0) * 0.08 + (tau * (260.0 + 90.0 * p) * t).sin() * 0.07;
            rustle * env
        }
        SoundEffect::PaintSplash => {
            // Bulle de peinture douce qui éclate
            let freq = (320.0 + 280.0 * progress) * p;
            let bubble = (tau * freq * t).sin();
            let fizz = pseudo_noise(t * 2400.0) * 0.16;
            (bubble * 0.22 + fizz) * env
        }
        SoundEffect::OrcBoing => {
            // "Boing!" cartoonesque quand on touche un orc
            let wobble = (tau * 18.0 * t).sin() * 65.0;
            let freq = (280.0 + 160.0 * progress + wobble) * p;
            ((tau * freq * t).sin() + 0.25 * (tau * freq * 2.0 * t).sin()) * 0.26 * env
        }
        SoundEffect::ConfettiExplosion => {
            // Accord joyeux majeur (Do-Mi-Sol-Do) + pétillement de confettis !
            let c5 = (tau * 523.25 * p * t).sin();
            let e5 = (tau * 659.25 * p * t).sin();
            let g5 = (tau * 783.99 * p * t).sin();
            let c6 = (tau * 1046.50 * p * t).sin();
            let sparkle = pseudo_noise(t * 3800.0) * (1.0 - progress).powf(2.5) * 0.28;
            let pop_bass = (tau * (170.0 - 80.0 * progress) * t).sin()
                * (1.0 - (progress * 4.0).min(1.0))
                * 0.35;
            let chord = (c5 + e5 + g5 + c6 * 0.7) * 0.11 * env;
            chord + sparkle + pop_bass
        }
        SoundEffect::Jump => {
            // Léger "whoosh" ascendant
            let freq = (240.0 + 440.0 * progress) * p;
            (tau * freq * t).sin() * 0.20 * env
        }
        SoundEffect::PlayerBoop => {
            // Rebond de bulle ludique (jamais agressif)
            let freq = (420.0 - 160.0 * progress) * p;
            ((tau * freq * t).sin() + 0.3 * (tau * freq * 0.5 * t).sin()) * 0.24 * env
        }
        SoundEffect::WaveFanfare => {
            // Arpège pentatonique enjoué pour une nouvelle vague
            let step = (t / 0.11) as usize;
            let freqs = [523.25, 659.25, 783.99, 1046.50, 1318.51];
            let f = freqs[step.min(freqs.len() - 1)];
            let local_t = t % 0.11;
            let note_env = (1.0 - (local_t / 0.11)).powf(1.2);
            (tau * f * t).sin() * 0.18 * note_env * (1.0 - progress * 0.4)
        }
        SoundEffect::GameOverChime => {
            // Petit jingle descendant doux quand les PV tombent à zéro
            let step = (t / 0.16) as usize;
            let freqs = [523.25, 440.00, 392.00, 329.63];
            let f = freqs[step.min(freqs.len() - 1)];
            let local_t = t % 0.16;
            let note_env = (1.0 - (local_t / 0.16)).powf(1.3);
            (tau * f * t).sin() * 0.22 * note_env
        }
    }
}

fn synth_music_sample(music_time: f32) -> f32 {
    // Petite mélodie marimba/carillon pentatonique douce et enjouée (Do majeur)
    const NOTES: [f32; 16] = [
        261.63, 329.63, 392.00, 523.25, 440.00, 392.00, 329.63, 293.66,
        329.63, 392.00, 523.25, 659.25, 587.33, 523.25, 392.00, 329.63,
    ];
    let beat_len = 0.28;
    let idx = ((music_time / beat_len) as usize) % NOTES.len();
    let local = music_time % beat_len;
    let env = (1.0 - local / beat_len).powf(2.2) * (local / 0.012).min(1.0);
    let freq = NOTES[idx];
    let tau = std::f32::consts::TAU;
    let bell = (tau * freq * music_time).sin() + 0.25 * (tau * freq * 2.0 * music_time).sin();
    let bass = (tau * (freq * 0.5) * music_time).sin() * 0.3;
    (bell * 0.10 + bass * 0.08) * env
}

/// Mixe `out.len() / channels` frames (entrelacées) depuis l'état partagé.
/// Commun à tous les backends (PulseAudio, CoreAudio) et testable sans carte son.
fn mix_chunk(
    state: &mut SharedAudioState,
    music_time: &mut f32,
    sample_rate: f32,
    channels: usize,
    out: &mut [f32],
) {
    let channels = channels.max(1);
    let dt = 1.0 / sample_rate;
    let vols = state.volumes;
    let audible = vols.enabled && !vols.muted && vols.master > 0.001;
    for frame in out.chunks_mut(channels) {
        let mut mix = 0.0f32;
        if audible {
            if vols.music > 0.001 {
                mix += synth_music_sample(*music_time) * vols.music;
            }
            if vols.sfx > 0.001 {
                for v in &state.voices {
                    mix += synth_voice(v) * vols.sfx;
                }
            }
            mix = (mix * vols.master).clamp(-0.92, 0.92);
        }
        for v in &mut state.voices {
            v.elapsed += dt;
        }
        *music_time += dt;
        frame.fill(mix);
    }
    state.voices.retain(|v| v.elapsed < v.duration);
}

fn pseudo_noise(x: f32) -> f32 {
    ((x * 12.9898).sin() * 43_758.547).fract() * 2.0 - 1.0
}

#[cfg(target_os = "linux")]
mod linux_pulse {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::ptr;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use libloading::Library;

    use super::{SharedAudioState, mix_chunk};

    const SAMPLE_RATE: u32 = 44_100;
    const CHANNELS: u8 = 2;
    const FRAMES_PER_CHUNK: usize = 512;
    const PA_STREAM_PLAYBACK: c_int = 1;
    const PA_SAMPLE_FLOAT32LE: c_int = 5;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type PaSimpleNew = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const PaBufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;

    type PaSimpleWrite = unsafe extern "C" fn(
        s: *mut c_void,
        data: *const c_void,
        bytes: usize,
        error: *mut c_int,
    ) -> c_int;

    type PaSimpleFree = unsafe extern "C" fn(s: *mut c_void);

    pub fn run_audio_thread(shared: Arc<Mutex<SharedAudioState>>, active_flag: Arc<AtomicBool>) {
        let lib = unsafe {
            Library::new("libpulse-simple.so.0")
                .or_else(|_| Library::new("libpulse-simple.so"))
        };
        let Ok(lib) = lib else {
            return;
        };

        let (pa_new, pa_write, pa_free) = unsafe {
            let Ok(pa_new) = lib.get::<PaSimpleNew>(b"pa_simple_new\0") else {
                return;
            };
            let Ok(pa_write) = lib.get::<PaSimpleWrite>(b"pa_simple_write\0") else {
                return;
            };
            let Ok(pa_free) = lib.get::<PaSimpleFree>(b"pa_simple_free\0") else {
                return;
            };
            (*pa_new, *pa_write, *pa_free)
        };

        let app_name = CString::new("Marthor").unwrap();
        let stream_name = CString::new("Game Audio").unwrap();
        let spec = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32LE,
            rate: SAMPLE_RATE,
            channels: CHANNELS,
        };
        let bytes_per_chunk = (FRAMES_PER_CHUNK * CHANNELS as usize * 4) as u32;
        let attr = PaBufferAttr {
            maxlength: bytes_per_chunk * 4,
            tlength: bytes_per_chunk * 2,
            prebuf: u32::MAX,
            minreq: bytes_per_chunk,
            fragsize: u32::MAX,
        };

        let mut error: c_int = 0;
        let handle = unsafe {
            pa_new(
                ptr::null(),
                app_name.as_ptr(),
                PA_STREAM_PLAYBACK,
                ptr::null(),
                stream_name.as_ptr(),
                &spec,
                ptr::null(),
                &attr,
                &mut error,
            )
        };
        if handle.is_null() {
            return;
        }

        active_flag.store(true, Ordering::Relaxed);

        let mut buffer = vec![0.0f32; FRAMES_PER_CHUNK * CHANNELS as usize];
        let mut music_time = 0.0f32;

        loop {
            {
                let Ok(mut state) = shared.lock() else {
                    break;
                };
                mix_chunk(
                    &mut state,
                    &mut music_time,
                    SAMPLE_RATE as f32,
                    CHANNELS as usize,
                    &mut buffer,
                );
            }

            let res = unsafe {
                pa_write(
                    handle,
                    buffer.as_ptr() as *const c_void,
                    buffer.len() * std::mem::size_of::<f32>(),
                    &mut error,
                )
            };
            if res < 0 {
                break;
            }
        }

        active_flag.store(false, Ordering::Relaxed);
        unsafe {
            pa_free(handle);
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_coreaudio {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

    use super::{SharedAudioState, mix_chunk};

    fn build_stream<T>(
        device: &cpal::Device,
        config: &StreamConfig,
        shared: Arc<Mutex<SharedAudioState>>,
        active_flag: Arc<AtomicBool>,
    ) -> Result<Stream, cpal::BuildStreamError>
    where
        T: SizedSample + FromSample<f32>,
    {
        let channels = config.channels as usize;
        let rate = config.sample_rate.0 as f32;
        let mut music_time = 0.0f32;
        let mut scratch: Vec<f32> = Vec::new();
        let err_flag = active_flag;
        device.build_output_stream(
            config,
            move |data: &mut [T], _| {
                scratch.resize(data.len(), 0.0);
                match shared.lock() {
                    Ok(mut state) => {
                        mix_chunk(&mut state, &mut music_time, rate, channels, &mut scratch)
                    }
                    Err(_) => scratch.fill(0.0),
                }
                for (dst, src) in data.iter_mut().zip(scratch.iter()) {
                    *dst = T::from_sample(*src);
                }
            },
            move |_err| err_flag.store(false, Ordering::Relaxed),
            None,
        )
    }

    /// `cpal::Stream` n'est pas `Send` sur macOS : il vit et meurt dans ce thread.
    pub fn run_audio_thread(shared: Arc<Mutex<SharedAudioState>>, active_flag: Arc<AtomicBool>) {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return;
        };
        let Ok(supported) = device.default_output_config() else {
            return;
        };
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let stream = match format {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, shared, active_flag.clone()),
            SampleFormat::I16 => build_stream::<i16>(&device, &config, shared, active_flag.clone()),
            SampleFormat::U16 => build_stream::<u16>(&device, &config, shared, active_flag.clone()),
            SampleFormat::I32 => build_stream::<i32>(&device, &config, shared, active_flag.clone()),
            _ => return,
        };
        let Ok(stream) = stream else {
            return;
        };
        if stream.play().is_err() {
            return;
        }
        active_flag.store(true, Ordering::Relaxed);
        // Garde le flux en vie pour toute la durée du processus.
        loop {
            std::thread::park();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(enabled: bool) -> SharedAudioState {
        SharedAudioState {
            volumes: VolumeState {
                enabled,
                muted: false,
                master: 1.0,
                sfx: 1.0,
                music: 0.0,
            },
            voices: Vec::new(),
        }
    }

    fn voice(kind: SoundEffect, duration: f32) -> ActiveVoice {
        ActiveVoice { kind, elapsed: 0.0, duration, pitch_scale: 1.0 }
    }

    #[test]
    fn mix_chunk_produces_sound_for_active_voice() {
        let mut st = state(true);
        st.voices.push(voice(SoundEffect::BlasterPew, 0.16));
        let mut t = 0.0;
        let mut buf = vec![0.0f32; 512 * 2];
        mix_chunk(&mut st, &mut t, 44_100.0, 2, &mut buf);
        assert!(buf.iter().any(|s| s.abs() > 1e-4), "buffer should not be silent");
        assert!(buf.iter().all(|s| s.abs() <= 0.92 && s.is_finite()));
    }

    #[test]
    fn mix_chunk_duplicates_mono_mix_on_all_channels() {
        let mut st = state(true);
        st.voices.push(voice(SoundEffect::Jump, 0.18));
        let mut t = 0.0;
        for channels in [1usize, 2, 6] {
            let mut st = SharedAudioState { volumes: st.volumes, voices: vec![voice(SoundEffect::Jump, 0.18)] };
            let mut buf = vec![0.0f32; 64 * channels];
            mix_chunk(&mut st, &mut t, 48_000.0, channels, &mut buf);
            for frame in buf.chunks(channels) {
                assert!(frame.iter().all(|s| *s == frame[0]));
            }
        }
    }

    #[test]
    fn mix_chunk_is_silent_when_disabled_or_muted() {
        let mut st = state(false);
        st.voices.push(voice(SoundEffect::Jump, 0.18));
        let mut t = 0.0;
        let mut buf = vec![1.0f32; 256];
        mix_chunk(&mut st, &mut t, 44_100.0, 2, &mut buf);
        assert!(buf.iter().all(|s| *s == 0.0));

        let mut st = state(true);
        st.volumes.muted = true;
        st.voices.push(voice(SoundEffect::Jump, 0.18));
        mix_chunk(&mut st, &mut t, 44_100.0, 2, &mut buf);
        assert!(buf.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn mix_chunk_retires_finished_voices_and_advances_music_time() {
        let mut st = state(true);
        st.voices.push(voice(SoundEffect::AdsToggle, 0.001));
        st.voices.push(voice(SoundEffect::WaveFanfare, 5.0));
        let mut t = 0.0;
        let mut buf = vec![0.0f32; 512];
        mix_chunk(&mut st, &mut t, 44_100.0, 2, &mut buf);
        assert_eq!(st.voices.len(), 1);
        assert!((t - 256.0 / 44_100.0).abs() < 1e-5);
    }

    #[test]
    fn mix_chunk_includes_music_when_enabled() {
        let mut st = state(true);
        st.volumes.music = 1.0;
        let mut t = 0.05;
        let mut buf = vec![0.0f32; 1024];
        mix_chunk(&mut st, &mut t, 44_100.0, 2, &mut buf);
        assert!(buf.iter().any(|s| s.abs() > 1e-4));
    }

    #[test]
    fn engine_queues_and_mutes() {
        let engine = SoundEngine::start(&AudioSettings {
            enabled: true,
            ..Default::default()
        });
        engine.play(SoundEffect::PaintSplash);
        engine.play_pitched(SoundEffect::Jump, 100.0);
        {
            let st = engine.shared.lock().unwrap();
            assert_eq!(st.voices.len(), 2);
            assert!((st.voices[1].pitch_scale - 1.35).abs() < 1e-6);
        }
        assert!(engine.toggle_mute());
        assert!(engine.is_muted());
        engine.play(SoundEffect::Jump);
        assert_eq!(engine.shared.lock().unwrap().voices.len(), 2);
    }

    #[test]
    fn engine_caps_concurrent_voices() {
        let engine = SoundEngine::start(&AudioSettings { enabled: true, ..Default::default() });
        for _ in 0..50 {
            engine.play(SoundEffect::BlasterPew);
        }
        assert!(engine.shared.lock().unwrap().voices.len() <= 20);
    }
}
