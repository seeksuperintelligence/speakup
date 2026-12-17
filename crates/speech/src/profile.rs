//! What each model family needs to give its best text. One place, so that adding a model to the
//! download list means adding a line here. The numbers come from measurements on an M3 Pro.
use crate::redecode;
use crate::take::{Live, Settings};
use transcribe_cpp as t;

/// The words a person speaks, as the app knows them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wishes {
    /// Two letter code such as "en"; `None` lets the model find out.
    pub language: Option<String>,
    /// Names and special words from the user's own list.
    pub vocabulary: Vec<String>,
    /// Let the model leave out "um" and false starts where it has such a switch.
    pub drop_fillers: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub settings: Settings,
    /// Options for live text.
    pub run: t::RunOptions,
}

/// Reads what the loaded model can do and picks the settings for it.
pub fn plan(model: &t::Model, wishes: &Wishes) -> t::Result<Plan> {
    let caps = model.capabilities()?;
    let settings = settings(&model.arch(), &model.variant(), caps.supports_streaming);
    let mut run = t::RunOptions { timestamps: t::TimestampKind::None, ..Default::default() };
    run.language = wishes.language.as_deref().and_then(|l| language(&caps.languages, l));
    if model.supports(t::Feature::Vocabulary) && !matches!(settings.live, Live::Stream { .. }) {
        run.vocabulary = wishes.vocabulary.clone();
    }
    if wishes.drop_fillers && model.supports(t::Feature::TranscriptStyle) {
        run.transcript_style = t::TranscriptStyle::Clean;
    }
    Ok(Plan { settings, run })
}

/// The model's own spelling of a language: "en" is "en-US" for some, and unknown ones are left out.
fn language(known: &[String], want: &str) -> Option<String> {
    let base = want.split(['-', '_']).next().unwrap_or(want);
    known
        .iter()
        .find(|k| k.eq_ignore_ascii_case(want))
        .or_else(|| known.iter().find(|k| k.split(['-', '_']).next().is_some_and(|b| b.eq_ignore_ascii_case(base))))
        .cloned()
}

pub fn settings(arch: &str, variant: &str, streams: bool) -> Settings {
    let repeat = |r: redecode::Settings| Settings { live: Live::Redecode(r), lead_ms: 300, tail_ms: 300, second_pass: false };
    if streams {
        let family = match arch {
            "parakeet" if variant.contains("unified") => Some(t::StreamExtension::ParakeetBuffered(t::ParakeetBufferedStreamOptions {
                left_ms: Some(5_600),
                chunk_ms: Some(160),
                right_ms: Some(320),
            })),
            "parakeet" => Some(t::StreamExtension::ParakeetStream(t::ParakeetStreamOptions { att_context_right: Some(3) })),
            "moonshine_streaming" => Some(t::StreamExtension::MoonshineStreaming(t::MoonshineStreamingOptions { min_decode_interval_ms: Some(240) })),
            _ => None,
        };
        let renew_after_ms = (arch == "moonshine_streaming").then_some(30_000);
        return Settings { live: Live::Stream { family, renew_after_ms }, lead_ms: 300, tail_ms: 600, second_pass: false };
    }
    match arch {
        "whisper" => repeat(redecode::Settings { interval_ms: 900, ..Default::default() }),
        _ => repeat(redecode::Settings::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_takes_the_models_own_spelling() {
        let k: Vec<String> = ["en-US", "en-GB", "de-DE"].map(String::from).to_vec();
        assert_eq!(language(&k, "en").as_deref(), Some("en-US"));
        assert_eq!(language(&k, "en-GB").as_deref(), Some("en-GB"));
        assert_eq!(language(&k, "de").as_deref(), Some("de-DE"));
        assert_eq!(language(&k, "hi"), None);
    }
}
