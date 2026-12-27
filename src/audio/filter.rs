use aec3::{nodes::audio::AudioFormat, pipelines::linear};
use anyhow::Result;
pub type Block = [f32; 480];

pub struct Filter {
    pipeline: linear::LinearPipeline,
}
impl Filter {
    pub fn new(delay: i32, denoise: bool) -> Result<Self> {
        let format = AudioFormat::ten_ms(48000, 1);
        let pipeline = linear::builder(format, format)
            .initial_delay_ms(delay)
            .enable_high_pass_filter(true)
            .enable_noise_suppression(denoise)
            .enable_gain_controller2(false)
            .build()?;
        Ok(Self { pipeline })
    }
    pub fn render(&mut self, frame: &Block) -> Result<()> {
        self.pipeline.handle_render_frame(frame)?;
        Ok(())
    }
    pub fn clean(&mut self, input: &Block) -> Result<Block> {
        let mut output = [0.; 480];
        if !self.pipeline.process_capture_frame(input, &mut output)? {
            output.fill(0.)
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_speaker_leak_is_reduced() -> Result<()> {
        let mut filter = Filter::new(40, false)?;
        let mut seed = 1234567u32;
        let mut history = std::collections::VecDeque::from([[0f32; 480]; 4]);
        let (mut raw, mut cleaned) = (0f64, 0f64);
        let mut prev = 0.;
        for step in 0..600 {
            let mut render = [0.; 480];
            for v in &mut render {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                prev = 0.82 * prev + 0.12 * ((seed as i32 as f32) / i32::MAX as f32);
                *v = prev;
            }
            let echo = history.pop_front().unwrap().map(|x| x * 0.52);
            history.push_back(render);
            filter.render(&render)?;
            let out = filter.clean(&echo)?;
            if step >= 300 {
                raw += echo.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
                cleaned += out.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            }
        }
        let reduction = 10. * (raw / cleaned.max(1e-12)).log10();
        println!("Echo reduction after convergence: {reduction:.1} dB");
        assert!(reduction > 10.);
        Ok(())
    }
    #[test]
    fn near_end_voice_is_not_silenced() -> Result<()> {
        let mut filter = Filter::new(40, false)?;
        let mut energy = 0.;
        for _ in 0..120 {
            let local =
                std::array::from_fn(|i| 0.1 * (i as f32 * std::f32::consts::TAU / 120.).sin());
            filter.render(&[0.; 480])?;
            energy += filter.clean(&local)?.iter().map(|x| x * x).sum::<f32>();
        }
        assert!(energy > 30.);
        Ok(())
    }
}
