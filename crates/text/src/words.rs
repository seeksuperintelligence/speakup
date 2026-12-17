//! Word lists. Each one answers one question of the rules in `cleaner.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub struct List(LazyLock<HashSet<&'static str>>);

impl List {
    pub fn has(&self, word: &str) -> bool {
        self.0.contains(word)
    }

    pub fn any_starts_with(&self, letters: &str) -> bool {
        self.0.iter().any(|w| w.starts_with(letters))
    }
}

macro_rules! lists {
    ($($(#[$doc:meta])* $name:ident = $($text:literal)+;)+) => {$(
        $(#[$doc])*
        pub static $name: List = List(LazyLock::new(|| concat!($($text, " "),+).split_whitespace().collect()));
    )+};
}

/// Sounds that carry no meaning in English, with doubled letters already squeezed ("ummm" is "um").
/// "Oh", "ah" and "hmm" can be a real answer and "mm" a unit, so they stay.
pub const FILLERS: &[&str] = &["um", "uh", "uhm", "umh", "er", "erm"];

/// Sounds that are no word in any language. "Um" is a German word, so it is not here.
pub const FILLERS_ANYWHERE: &[&str] = &["uh", "uhm", "äh", "ähm", "öh", "öhm", "øh", "øhm", "euh", "ehm"];

lists! {
    /// Small words that people stumble on and that cannot end a phrase, so a repeat is a slip even
    /// with a comma in between: "I, I think".
    SLIPS =
        "i a an the and but or as if than because when we he she they my your our their just to of in on at for "
        "from with by it's i'm that's they're i've we're you're he's she's there's we've i'd i'll we'll let's every into "
        "until while which who";

    /// Small words that can end a phrase ("when I saw it, it was broken"): a slip only with no comma.
    /// Every other repeat stays: "that that", "told you you", "very very".
    SLIPS_WITHOUT_COMMA =
        "it you this these those them his its is are was were be been has could would should what how where some any "
        "about then also once";

    /// After these a new clause starts, so a double "it" or "you" is a slip: "but it, it was not".
    /// Elsewhere the first one can end a clause: "I told you you could go".
    OPENERS = "and but so because that if when think well yeah do did can are is was";

    /// The careful part of it. "If he is, he is" is not a slip.
    BEFORE_PAIR = "and but so because well yeah";

    /// "waiting for for a week", "log in in the browser": the first one belongs to the verb.
    TAKES_PARTICLE =
        "wait waited waiting look looked looking ask asked asking hope hoped hoping search searching searched pay paid "
        "paying care cared work worked working come comes came coming log logged logging sign signed signing check "
        "checked checking move moved moving turn turned turning put get got getting go goes going went gone swim swam "
        "swimming live lived living stay stayed staying fill filled hand handed tune tuned kick kicked give gave join "
        "joined jump jumped plug plugged laughed laugh looked up listen listened listening belong belongs talked "
        "talking spoke speaking believe believed interested break broke broken call called hold let set carry carried "
        "try tried keep kept go dream dreamed sleep slept sit sat stand stood used";

    /// "in the in the": a small word and then one of these, twice, is always a slip.
    PAIR_END =
        "the a an my your our their his of with from at for into if because i we he she they i'm it's we're they're "
        "he's she's that's there's";

    /// "I think I think we should"
    SUBJECTS = "i we he she they you it there";
    PAIR_VERBS =
        "is was are were am have has had can could will would should might don't didn't doesn't can't won't haven't "
        "think thought just want wanted need guess like";
    /// "do you do you want"
    ASKING = "do did does can could will would should is are was were have has if when because let";

    /// "I did this this morning"
    AFTER_THIS =
        "morning afternoon evening night week weekend month year time way summer winter spring fall monday tuesday "
        "wednesday thursday friday saturday sunday";

    /// Words that go on after a "so" at the beginning.
    AFTER_SO =
        "i we he she they you it i'm it's we're they're he's she's that's the a an this that these my our your if when "
        "what how why where is are was do did can let's basically actually yeah";

    /// Earlier in the sentence one of these makes "is is" right: "what it is is a mess", "life as it is is hard".
    CLEFT = "what whatever who whoever where wherever how all everything anything whichever that as though than";

    /// Words that cannot close a sentence.
    CANNOT_END =
        "the a an and or but if because my your our their i we he she they to of with from at for into as by i'm it's "
        "we're they're he's she's";

    /// Complete words of two and three letters. A shorter piece such as "th" is the start of a word.
    SHORT =
        "am an as at be by do go he hi if in is it me my no of oh ok on or so to up us we act add ago aid aim air "
        "all and any are arm art ask ate bad bag ban bar bat bed bee bet big bit box boy bug bus but buy bye can cap "
        "car cat cow cry cup cut dad day did die dig dog dot dry due ear eat egg end err eye far fat few fit fix fly "
        "for fox fun gap gas get god got gun guy gym had has hat her hey him his hit hot how hub huh ice ill ink its "
        "ivy jam jet job joy key kid lab law lay led leg let lie lip log lot low mad man map may men met mix mom mud "
        "net new nor not now nut odd off oil old one our out own pan pay pen per pet pig pin pop pot pub put ran raw "
        "red rid row rub run sad sat saw say sea see set sex she shy sit six ski sky son spy sum sun tag tap tax tea "
        "ten the tie tip toe too top toy try two use van via war was way wet who why win won wow yes yet you zoo";

    /// No comma belongs after these, so nothing is left of ", um," behind them.
    NO_COMMA_AFTER =
        "the a an to of in on at for with from by about into and or that because if when where while than as is are "
        "was were be been am i we he she they my your our their his its can could will would should do does did have "
        "has had not very just gonna wanna gotta i'm you're we're they're he's she's it's that's there's let's don't "
        "can't won't didn't doesn't isn't wasn't who which some any every each this these those think thought guess "
        "know believe hope mean say said says want wanted need needed feel felt like see get got make made take "
        "really kind sort";

    /// No comma belongs before these after an um.
    NO_COMMA_BEFORE = "is are was were has had can could will would should to of for with by from at into that than";

    /// "Like twenty people" means about twenty, so that "like" says something.
    NUMBERS =
        "one two three four five six seven eight nine ten eleven twelve fifteen twenty thirty forty fifty sixty "
        "seventy eighty ninety hundred thousand half a";

    /// "The word um": here the sound is what the sentence is about.
    MENTIONS = "word words filler fillers";
}

/// The most common words of eleven languages, one language per line, counted in Tatoeba sentences.
/// 1 for a word of another language, -1 for an English one, 0 when it does not tell.
pub fn foreignness(word: &str) -> i32 {
    static HINTS: LazyLock<HashMap<&'static str, (bool, bool)>> = LazyLock::new(|| {
        let mut hints: HashMap<&str, (bool, bool)> = HashMap::new();
        for line in include_str!("languages.txt").lines() {
            let Some((language, words)) = line.split_once(' ') else { continue };
            for word in words.split(' ') {
                let hint = hints.entry(word).or_default();
                if language == "en" { hint.0 = true } else { hint.1 = true }
            }
        }
        hints
    });
    match HINTS.get(word) {
        Some((english, foreign)) => i32::from(*foreign) - i32::from(*english),
        // English hardly needs a letter such as ã or ü.
        None => i32::from(word.chars().any(|c| c.is_alphabetic() && !c.is_ascii())),
    }
}
