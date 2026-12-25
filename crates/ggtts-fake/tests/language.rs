//! #1391: the latent test engine takes a language, and each one draws its own frames, so a front end that drops or
//! changes the value is heard. The token fake takes none.

use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_core::options::LANGUAGES;
use ggtts_fake::latent::LatentFake;
use ggtts_fake::{listed_language, scripted_with, Settings};

fn frames(e: &mut dyn Engine) -> Vec<f32> {
    let request = ChunkRequest {
        text: "今日好熱，我哋去游水。",
        seed: 3,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    };
    let draw = e.generate(&request).unwrap();
    draw.units.as_latents().unwrap().frames.clone()
}

#[test]
fn each_language_draws_its_own_frames() {
    let unset = frames(&mut LatentFake::new(1));
    let drawn: Vec<_> = LANGUAGES
        .iter()
        .map(|l| {
            let settings = Settings {
                language: listed_language(Some(l)),
                ..Default::default()
            };
            (*l, frames(scripted_with("fake-latent", &settings).unwrap().as_mut()))
        })
        .collect();
    for (i, (a, x)) in drawn.iter().enumerate() {
        assert_eq!(
            *x == unset,
            *a == "zh",
            "{a}: only the default draws what an unset option does"
        );
        for (b, y) in &drawn[i + 1..] {
            assert_ne!(x, y, "{a} and {b} draw the same frames");
        }
    }
}

/// It lists every value of the option but `auto`, and refuses none.
#[test]
fn it_lists_the_languages_it_takes() {
    let listing = LatentFake::new(1).languages();
    let mut asked: Vec<&str> = listing.languages.iter().flat_map(|l| l.asked_as.clone()).collect();
    asked.sort_unstable();
    let mut want: Vec<&str> = LANGUAGES.iter().copied().filter(|l| *l != "auto").collect();
    want.sort_unstable();
    assert_eq!(asked, want);
    assert!(listing.missing.is_empty() && listing.unchecked.is_empty() && listing.defect.is_none());
    assert_eq!(
        scripted_with("fake", &Settings::default()).unwrap().languages(),
        Default::default()
    );
}
