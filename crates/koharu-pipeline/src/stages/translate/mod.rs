//! Translation: a turn per page in page order, or per few pages when the user
//! sets so, after a history of the project's earlier pages as they are now, so a
//! fix the user made to a name is what the model reads next, and closing the
//! project loses nothing. A page is
//! its texts as a JSON object numbered in reading order, and its answer must
//! keep the keys, held to a schema; an answer echoing the page before's is
//! asked again without the history it copied. A text given back unchanged, such
//! as a copyright line or a "!?", is in the target's script already, so it
//! keeps its own lettering.

pub use glossary::{FoundName, Glossary, Spelling, Term, find_names};
pub use placement::Trouble;

mod conversation;
mod glossary;
mod model;
mod placement;
mod turn;

use std::collections::HashMap;

use anyhow::{Context as _, Result, ensure};
use base64::Engine as _;
use icu_experimental::displaynames::{
    DisplayNamesOptions, DisplayNamesPreferences,
    multi::{LanguageDisplayNames, LocaleDisplayNamesFormatter},
};
use icu_locale::LocaleExpander;
use icu_locale_core::{LanguageIdentifier, Locale, langid, subtags::language};
use indoc::formatdoc;
use koharu_llm::rig::{completion::Reasoning, driver::DynModel};
use koharu_scene::{Block, Layer, LayerId, Op, PageId, Project, Text};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Value, json};
use tokio::sync::OwnedMutexGuard;
use tracing::{Instrument as _, info_span};

pub(crate) use self::conversation::{Conversation, Conversations};
use self::turn::Turn;
use super::{Member, Stopped, Task, action, key, writable};
use crate::{PipelineConfig, Stage};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(specta::Type)]
pub struct TranslatorConfig {
    /// A `vendor/model` reference, as koharu-llm connects one.
    pub model: String,
    /// A language CLDR names in English.
    #[serde(deserialize_with = "target")]
    #[specta(type = String)]
    pub target: LanguageIdentifier,
    /// The user's own instructions to the model, in any language and form,
    /// such as a name's spelling or the tone; they follow Koharu's own system
    /// prompt as written, and can't replace it.
    pub instructions: String,
    /// Whether each page's turn shows the model the page itself beside its
    /// texts, as an image goes with a chat message to OpenAI's and Gemini's
    /// models; a model that reads no images goes without it.
    pub vision: bool,
    /// How much the model reasons before it answers: off, or one of rig's
    /// portable levels after OpenAI's `reasoning_effort`, written as one word;
    /// the model's own default when unset. rig refuses off for a model that
    /// can't stop reasoning.
    #[serde(with = "koharu_llm::reasoning")]
    #[specta(type = Option<String>)]
    pub reasoning: Option<Reasoning>,
    /// The most pages a turn asks for, from 1 to 20. More of them take fewer
    /// requests, each sending the history once; a turn of several that gets no
    /// answer is asked again page by page.
    #[serde(deserialize_with = "pages")]
    #[specta(type = u8)]
    pub pages: u8,
    /// The open project's, which the app gives; the settings file never holds
    /// it.
    #[serde(skip)]
    #[specta(skip)]
    pub glossary: Glossary,
}

impl Default for TranslatorConfig {
    fn default() -> Self {
        Self {
            // On 16 Blue Archive pages 9B read names and meaning that 2B
            // missed, such as Shale for シャーレ where 2B wrote "tray", at
            // about twice the decoding time.
            model: "koharu/index-translate-9b".to_owned(),
            target: langid!("en"),
            instructions: String::new(),
            vision: false,
            reasoning: None,
            pages: 1,
            glossary: Glossary::default(),
        }
    }
}

/// The system prompt: Index-Translate's structured-data template in English,
/// as bilibili/Index-Translate's `docs/prompts.md` gives it
/// (93ac63774d1c6939aec05e6f0f191bf90f225365, Apache-2.0), for the JSON the
/// answer is parsed by; then the user's instructions as they wrote them,
/// whatever their form; then the glossary as the same file's constrained
/// translation gives terminology. It's all of it on every turn, as a prompt
/// that changed would have the history read again.
fn system(config: &TranslatorConfig) -> Result<String> {
    // By the setting rather than the pages a turn has, so what a model or a
    // provider keeps of the prompt serves a shorter turn too.
    let texts = match config.pages {
        1 => "a page's texts",
        _ => "the texts of a page, or of several in a row,",
    };
    let template = formatdoc! {"
        Translate the manga text in each message into {target}. Each message is {texts} as a JSON object, numbered in reading order: translate only the values, and never alter the structure or the keys. Output only the translated JSON, without any explanation.",
        target = name(&config.target)?,
    };
    let mut parts = vec![template];
    let instructions = config.instructions.trim();
    if !instructions.is_empty() {
        parts.push(instructions.to_owned());
    }
    parts.extend(config.glossary.constraints());
    Ok(parts.join("\n\n"))
}

fn target<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LanguageIdentifier, D::Error> {
    let target = LanguageIdentifier::deserialize(deserializer)?;
    name(&target).map_err(D::Error::custom)?;
    Ok(target)
}

fn pages<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    match u8::deserialize(deserializer)? {
        pages @ 1..=20 => Ok(pages),
        pages => Err(D::Error::custom(format!(
            "a translation turn takes 1 to 20 pages, not {pages}"
        ))),
    }
}

/// A page's texts, and the page as a JPEG in base 64 when the model sees it.
struct Page {
    member: Member,
    /// Each block and its source's language.
    blocks: Vec<(LayerId, LanguageIdentifier)>,
    texts: Vec<String>,
    image: Option<String>,
}

/// Translates the task's pages in one turn. Several that get no answer fail as
/// one, for the scheduler to ask for each alone.
pub(crate) async fn translate(
    task: &Task,
    config: &PipelineConfig,
    mut conversation: OwnedMutexGuard<Conversation>,
) -> Result<()> {
    let members: Vec<&Member> = task.members.iter().collect();
    let translator = config.translator.clone();
    let read = task.members.clone();
    let (vision, target) = (translator.vision, translator.target.clone());
    let glossary = translator.glossary.clone();
    let (pages, history) = tokio::task::spawn_blocking(move || {
        let mut pages = Vec::new();
        for member in &read {
            let index = member.index + 1;
            let _span = info_span!("read", stage = %Stage::Translate, page = index).entered();
            pages.extend(page(member, vision)?);
        }
        let project = read[0].session.lock().project();
        let history = conversation::history(&project, read[0].page, &target, &glossary);
        anyhow::Ok((pages, history))
    })
    .await??;
    if pages.is_empty() {
        return Ok(());
    }
    let conversation = &mut *conversation;
    let model = match key(Stage::Translate, config) {
        // A local model loads on the GPU thread, which only hands it over:
        // its engine runs on a thread of its own, so the turn waits off the
        // GPU thread, and the other stages go on.
        Some(key) => {
            let (reference, images) = (translator.model.clone(), translator.vision);
            task.inference(&members, move |models| {
                let model = models.get(&key, |_| model::load(&reference, images))?;
                Ok(DynModel::clone(model))
            })
            .await?
        }
        None => {
            task.started(&members);
            conversation.hosted(&translator).await?
        }
    };
    let texts: Vec<String> = pages.iter().flat_map(|page| page.texts.clone()).collect();
    let mut turn = Turn::new(
        system(&translator)?,
        target_lang(&translator.target),
        &texts,
    );
    turn.images = pages.iter().filter_map(|it| it.image.as_deref()).collect();
    turn.reasoning = translator.reasoning;
    turn.shared = (members.len() > 1).then(|| pages[0].texts.len());
    let answer = turn
        .take(conversation, &history, &model)
        .instrument(info_span!("llm", pages = pages.len(), texts = texts.len()));
    let translations = tokio::select! {
        answer = answer => answer?,
        () = members[0].cancel.cancelled() => return Err(Stopped.into()),
    };
    let mut translations = translations.into_iter();
    for page in pages {
        // The blocks go first, as a zip takes one more from its first.
        let translated = page
            .blocks
            .into_iter()
            .zip(translations.by_ref())
            .map(|((block, source), text)| Translated {
                block,
                source,
                text,
                placed: None,
            })
            .collect();
        // Placing measures the texts, which waits for a font that isn't in
        // yet, so it's done before the project is held to write them.
        let (read, target) = (page.member.clone(), translator.target.clone());
        let translated = tokio::task::spawn_blocking(move || {
            let index = read.index + 1;
            let _span = info_span!("place", stage = %Stage::Translate, page = index).entered();
            let project = read.session.lock().project();
            placed(&project, read.page, translated, &target)
        })
        .await??;
        let translator = translator.clone();
        page.member
            .apply(Stage::Translate, move |session| {
                Ok(written(&session.project(), translated, &translator))
            })
            .await?;
    }
    Ok(())
}

/// The page's texts the task works on, and the page itself when the model
/// sees it; `None` when it has no text.
fn page(member: &Member, vision: bool) -> Result<Option<Page>> {
    // A page with no scan, such as a blank one with typed text, goes
    // without its image.
    let seen = if vision { member.scan()? } else { None };
    let (project, image) = match seen {
        Some((project, scan)) => (project, Some(sight(&scan)?)),
        None => (member.session.lock().project(), None),
    };
    let (blocks, texts): (Vec<_>, Vec<_>) = member
        .blocks(&project)
        .into_iter()
        .map(|(id, block)| {
            let text = block.source.content.text();
            ((id, block.source.language.clone()), text)
        })
        .filter(|(_, text)| !text.trim().is_empty())
        .unzip();
    Ok((!texts.is_empty()).then(|| Page {
        member: member.clone(),
        blocks,
        texts,
        image,
    }))
}

/// The longest side of the page a model sees, in pixels: about 1,120 image
/// tokens to Index-Translate, above the 1,024 llama.cpp asks of Qwen-VL
/// models, where the whole scan took 4,050 and read no better.
const SIGHT: u32 = 1280;

/// `scan` at `SIGHT` as a JPEG in base 64. Each pixel averages the scan's
/// under it: a fraction of Lanczos's time, and the page is on the
/// translation's critical path.
fn sight(scan: &image::DynamicImage) -> Result<String> {
    let page = scan.thumbnail(SIGHT, SIGHT).to_rgb8();
    let mut bytes = Vec::new();
    page.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Jpeg,
    )?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// A block's new translation.
struct Translated {
    block: LayerId,
    /// Its source's language.
    source: LanguageIdentifier,
    text: String,
    /// The patch placing it, unless it isn't written.
    placed: Option<Value>,
}

/// Whether `text` is `block`'s source given back: its clean-up would erase
/// the lettering for the translation to redraw it in another hand.
fn unchanged(block: &Block, text: &str) -> bool {
    text.trim() == block.source.content.text().trim()
}

/// What a text given back unchanged leaves in its layer's `koharu` namespace:
/// the target it was asked in, and the text, so a run that skips what's done
/// asks again only once either is another.
fn given_back(block: &Block, target: &LanguageIdentifier) -> Value {
    json!({"targetLanguage": target, "source": block.source.content.text()})
}

/// Whether `layer`, `block`'s, needs no translation into `target`: it has one,
/// or one the user typed, whose language is undetermined, or it has none as
/// its text was given back unchanged.
pub(crate) fn done(layer: &Layer, block: &Block, target: &LanguageIdentifier) -> bool {
    // A cleared translation keeps its style, and is blank.
    let translation = (block.translation.as_ref())
        .filter(|translation| !translation.content.text().trim().is_empty());
    match translation {
        Some(Text { language, .. }) => {
            language == target || *language == LanguageIdentifier::UNKNOWN
        }
        None => (layer.attributes.get("koharu"))
            .and_then(|values| values.get("unchanged"))
            .is_some_and(|unchanged| *unchanged == given_back(block, target)),
    }
}

/// `translated` placed on `page`, as it is now.
fn placed(
    project: &Project,
    page: PageId,
    mut translated: Vec<Translated>,
    target: &LanguageIdentifier,
) -> Result<Vec<Translated>> {
    let texts: Vec<(LayerId, String)> = translated
        .iter()
        .filter(|each| {
            writable(project, each.block).is_some_and(|block| !unchanged(block, &each.text))
        })
        .map(|each| (each.block, each.text.clone()))
        .collect();
    if texts.is_empty() {
        return Ok(translated);
    }
    let mut patches: HashMap<LayerId, Value> = placement::place(project, page, &texts, target)?
        .into_iter()
        .collect();
    for each in &mut translated {
        each.placed = patches.remove(&each.block);
    }
    Ok(translated)
}

/// The ops that place again the translations of `page` in any trouble of
/// `kinds`; none when it has no such text. Locked and hidden ones stay.
pub fn refit(project: &Project, page: PageId, kinds: &[Trouble]) -> crate::Result<Vec<Op>> {
    let placed = placement::refit(project, page, kinds).map_err(|source| crate::Error::Stage {
        stage: Stage::Translate,
        source,
    })?;
    Ok(placed
        .into_iter()
        .map(|(id, patch)| Op::UpdateLayer {
            layer: id.into(),
            patch,
        })
        .collect())
}

/// The ops writing each block's translation, as it's placed, into the project
/// as it is now.
fn written(project: &Project, translated: Vec<Translated>, config: &TranslatorConfig) -> Vec<Op> {
    let target = &config.target;
    let mut ops = Vec::new();
    for each in translated {
        let block = each.block;
        let Some(found) = writable(project, block) else {
            continue;
        };
        let Some(placed) = each.placed else {
            if unchanged(found, &each.text) {
                ops.push(Op::UpdateLayer {
                    layer: block.into(),
                    patch: json!({"translation": null, "cleanup": {"visible": false}}),
                });
                ops.push(Op::SetAttribute {
                    layer: block.into(),
                    namespace: "koharu".to_owned(),
                    key: "unchanged".to_owned(),
                    value: Some(given_back(found, target)),
                });
            }
            continue;
        };
        ops.push(Op::SetText {
            layer: block.into(),
            text: each.text,
        });
        ops.push(Op::UpdateLayer {
            layer: block.into(),
            patch: placed,
        });
        ops.push(Op::UpdateLayer {
            layer: block.into(),
            patch: json!({"translation": {"language": target}, "cleanup": {"visible": true}}),
        });
        let parameters = json!({"sourceLanguage": each.source, "targetLanguage": target});
        ops.push(Op::SetAttribute {
            layer: block.into(),
            namespace: "c2pa".to_owned(),
            key: "translation".to_owned(),
            value: Some(action("c2pa.translated", &config.model, Some(parameters))),
        });
    }
    ops
}

/// The target as it's named: Chinese by its script, which its region implies,
/// and another language without a region its language implies, as ja-JP is
/// Japanese.
fn named(target: &LanguageIdentifier) -> LanguageIdentifier {
    let mut target = target.clone();
    let expander = LocaleExpander::new_extended();
    if target.language == language!("zh") {
        expander.maximize(&mut target);
        target.region = None;
    } else {
        expander.minimize(&mut target);
    }
    target
}

/// The target as PLaMo 3 Translate's chat template reads `target_lang`: the
/// language and the script it's [`named`] by, in lower case, such as `zh-hans`.
fn target_lang(target: &LanguageIdentifier) -> String {
    let mut target = named(target);
    target.region = None;
    target.to_string().to_ascii_lowercase()
}

/// The target's plain English name from CLDR, such as Simplified Chinese, as
/// it's [`named`]. A language CLDR doesn't name fails, rather than going in as
/// its tag.
fn name(target: &LanguageIdentifier) -> Result<String> {
    let target = named(target);
    let english = DisplayNamesPreferences::from(&langid!("en"));
    let options = DisplayNamesOptions::default();
    let languages = LanguageDisplayNames::try_new(english, options)
        .context("couldn't load CLDR's language names")?;
    ensure!(
        languages.of(target.language).is_some(),
        "CLDR has no English name for {target}"
    );
    let locales = LocaleDisplayNamesFormatter::try_new(english, options)
        .context("couldn't load CLDR's locale names")?;
    Ok(locales.of(&Locale::from(target)).into_owned())
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use koharu_scene::{Edit, Session};

    use super::*;

    #[test]
    fn a_balloon_locked_while_translating_leaves_the_others_their_translation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        let block = |x: f64| {
            json!({"kind": "block", "source": {
                "content": "猫", "language": "ja",
                "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 40.0, "height": 120.0}}},
            }})
        };
        session.apply(Edit {
            label: "test".to_owned(),
            ops: serde_json::from_value(json!([
                {"op": "add_page", "id": "$p", "index": 0, "size": {"width": 400, "height": 400}},
                {"op": "add_layer", "id": "$balloon", "page": "$p", "index": 0,
                    "layer": {"kind": "balloon", "outline": "M0 0 L200 0 L200 160 L0 160 Z"}},
                {"op": "add_layer", "page": "$p", "parent": "$balloon", "index": 0,
                    "layer": block(20.0)},
                {"op": "add_layer", "page": "$p", "index": 1, "layer": block(220.0)},
                // The lock comes on after the translator read the page.
                {"op": "update_layer", "layer": "$balloon", "patch": {"locked": true}},
            ]))?,
        })?;
        let project = session.project();
        let page = project.pages().next().context("a page")?.id;
        let translated = project
            .blocks(page)?
            .into_iter()
            .map(|(block, _)| Translated {
                block,
                source: langid!("ja"),
                text: "Cat".to_owned(),
                placed: Some(json!({})),
            })
            .collect();
        let ops = written(&project, translated, &TranslatorConfig::default());
        session.apply(Edit {
            label: "translate".to_owned(),
            ops,
        })?;
        let translations: Vec<Option<String>> = session
            .project()
            .blocks(page)?
            .into_iter()
            .map(|(_, block)| block.translation.as_ref().map(|text| text.content.text()))
            .collect();
        assert_eq!(translations, [None, Some("Cat".to_owned())]);
        Ok(())
    }

    #[test]
    fn the_history_leaves_out_what_the_glossary_writes_otherwise() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        let block = |source: &str, translation: &str| {
            let frame = json!({"box": {"bounds": {"x": 0, "y": 0, "width": 40, "height": 40}}});
            json!({"op": "add_layer", "page": "$p", "index": 0, "layer": {"kind": "block",
                "source": {"content": source, "language": "ja", "frame": frame},
                "translation": {"content": translation, "language": "en", "frame": frame}}})
        };
        session.apply(Edit {
            label: "test".to_owned(),
            ops: serde_json::from_value(json!([
                {"op": "add_page", "id": "$p", "index": 0, "size": {"width": 400, "height": 400}},
                {"op": "add_page", "index": 1, "size": {"width": 400, "height": 400}},
                block("虎鉄が来た", "Tetsu is here."),
                // It holds the other name only as a part of its own.
                block("虎鉄之進だ", "IT'S KOTETSUNOSHIN."),
                block("猫だ", "A cat."),
            ]))?,
        })?;
        let project = session.project();
        let next = project.pages().nth(1).context("a page")?.id;
        let term = |source: &str, target: &str| Term {
            source: source.to_owned(),
            target: target.to_owned(),
        };
        let mut glossary = Glossary::default();
        let sources = |glossary: &Glossary| -> Vec<String> {
            let history = conversation::history(&project, next, &langid!("en"), glossary);
            let mut sources = history[0].texts.clone();
            sources.sort();
            sources
        };
        assert_eq!(sources(&glossary), ["猫だ", "虎鉄が来た", "虎鉄之進だ"]);
        glossary.terms = vec![term("虎鉄", "Tiger"), term("虎鉄之進", "Kotetsunoshin")];
        assert_eq!(sources(&glossary), ["猫だ", "虎鉄之進だ"]);
        Ok(())
    }

    /// A text given back unchanged has no translation, and yet is done, in the
    /// target it was asked in, while it reads the same and has none.
    #[test]
    fn a_text_given_back_is_done() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        session.apply(Edit {
            label: "test".to_owned(),
            ops: serde_json::from_value(json!([
                {"op": "add_page", "id": "$p", "index": 0, "size": {"width": 400, "height": 400}},
                {"op": "add_layer", "page": "$p", "index": 0,
                    "layer": {"kind": "block", "source": {"content": "©2026"}}},
            ]))?,
        })?;
        let project = session.project();
        let page = project.pages().next().context("a page")?.id;
        let block = project.blocks(page)?[0].0;
        let translated = vec![Translated {
            block,
            source: langid!("ja"),
            text: "©2026".to_owned(),
            placed: None,
        }];
        let done = |session: &Session, target| -> Result<bool> {
            let project = session.project();
            let found = writable(&project, block).context("the block")?;
            Ok(done(project.layer(block)?, found, &target))
        };
        assert!(!done(&session, langid!("en"))?);
        session.apply(Edit {
            label: "translate".to_owned(),
            ops: written(&project, translated, &TranslatorConfig::default()),
        })?;
        assert!(done(&session, langid!("en"))?);
        assert!(!done(&session, langid!("fr"))?);
        let edit = |session: &mut Session, ops| -> Result<()> {
            session.apply(Edit {
                label: "test".to_owned(),
                ops: serde_json::from_value(ops)?,
            })?;
            Ok(())
        };
        // Translated since, into another language, which then shows.
        edit(
            &mut session,
            json!([
                {"op": "set_text", "layer": block, "text": "©2026, tous droits"},
                {"op": "update_layer", "layer": block, "patch": {"translation": {"language": "fr"}}},
            ]),
        )?;
        assert!(!done(&session, langid!("en"))?);
        assert!(done(&session, langid!("fr"))?);
        edit(
            &mut session,
            json!([{"op": "update_layer", "layer": block,
                "patch": {"translation": null, "source": {"content": "猫"}}}]),
        )?;
        assert!(!done(&session, langid!("en"))?);
        Ok(())
    }

    #[test]
    fn a_language_cldr_doesnt_name_fails() {
        let language = LanguageIdentifier::try_from_str("xx").expect("a tag");
        assert!(name(&language).is_err());
    }

    #[test]
    fn instructions_follow_the_whole_template() {
        let template = system(&TranslatorConfig::default()).expect("English names it");
        let config = TranslatorConfig {
            instructions: indoc! {"

                シャーレはSchaleと訳す。

                敬称は残す。

            "}
            .to_owned(),
            ..Default::default()
        };
        let instructed = formatdoc! {"
            {template}

            シャーレはSchaleと訳す。

            敬称は残す。",
            template = template,
        };
        assert_eq!(system(&config).expect("English names it"), instructed);

        let term = |source: &str, target: &str| Term {
            source: source.to_owned(),
            target: target.to_owned(),
        };
        let mut config = TranslatorConfig {
            glossary: Glossary {
                terms: vec![
                    term("虎鉄", "Kotetsu"),
                    term("月影", ""),
                    term("虎鉄之進", "Kotetsunoshin"),
                ],
                notes: "Kotetsu calls Kotetsunoshin \"boss\".\n".to_owned(),
            },
            ..config
        };
        assert_eq!(
            system(&config).expect("English names it"),
            formatdoc! {"
                {instructed}

                [Constraints]
                1. [Hard Constraint] Terminology mapping: 虎鉄之進 -> Kotetsunoshin; 虎鉄 -> Kotetsu
                2. [Note] Kotetsu calls Kotetsunoshin \"boss\"."}
        );
        config.instructions.clear();
        config.glossary.terms.retain(|term| term.target.is_empty());
        assert_eq!(
            system(&config).expect("English names it"),
            formatdoc! {"
                {template}

                [Constraints]
                1. [Note] Kotetsu calls Kotetsunoshin \"boss\"."}
        );
        config.glossary.notes.clear();
        assert_eq!(system(&config).expect("English names it"), template);
    }
}
