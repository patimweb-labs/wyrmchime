#![cfg(feature = "desktop")]
use anyhow::{ensure, Result};
use std::time::{Duration, Instant};
use wyrmchime::audio::{Engine, Settings};

#[test]
#[ignore = "Requires synthetic SDL disk input/output. Never uses physical devices."]
fn disk_audio() -> Result<()> {
    ensure!(std::env::var("SDL_AUDIODRIVER").as_deref() == Ok("disk"));
    let dir = std::env::temp_dir().join(format!("wyrmchime-audio-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let input = dir.join("test.raw");
    let out = dir.join("out.raw");
    let pcm: Vec<_> = (0..48000 * 7)
        .flat_map(|i| {
            ((i as f32 * std::f32::consts::TAU * 450. / 48000.).sin() * 0.28).to_le_bytes()
        })
        .collect();
    std::fs::write(&input, pcm)?;
    std::env::set_var("SDL_DISKAUDIOFILEIN", &input);
    std::env::set_var("SDL_DISKAUDIOFILE", &out);
    let sdl = sdl2::init().map_err(anyhow::Error::msg)?;
    let sys = sdl.audio().map_err(anyhow::Error::msg)?;
    let mut engine = Engine::new(
        &sys,
        Settings {
            ptt: true,
            denoise: false,
            ..Default::default()
        },
    )?;
    let start = Instant::now();
    let mut sent = 0;
    let mut level = 0f32;
    while start.elapsed() < Duration::from_secs(3) {
        let ms = start.elapsed().as_millis();
        let active = (800..2100).contains(&ms);
        let test = ms < 700;
        let frames = engine.step(&sys, true, active, test, false)?;
        if test {
            level = level.max(engine.level);
        }
        if !active {
            assert!(frames.is_empty());
        }
        for frame in frames {
            engine.receive(2, sent, &frame)?;
            sent += 1;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    engine.begin_measurement();
    let deadline = Instant::now() + Duration::from_secs(6);
    while engine.measurement().len() < wyrmchime::audio::MEASURE_BLOCKS && Instant::now() < deadline
    {
        assert!(engine.step(&sys, true, true, true, true)?.is_empty());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(engine.measurement().len(), wyrmchime::audio::MEASURE_BLOCKS);
    assert!(engine
        .measurement()
        .iter()
        .any(|(rms, peak)| *rms > 0.01 && peak >= rms));
    drop(engine);
    let data = std::fs::read(out)?;
    let peak = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from_le_bytes(*p).abs())
        .fold(0f32, f32::max);
    println!("Frames {sent}, test RMS {level:.3}, playback peak {peak}");
    assert!(level > 0.01 && sent > 25 && peak > 0.02 && peak <= 1.0);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
