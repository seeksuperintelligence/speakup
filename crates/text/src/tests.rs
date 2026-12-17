use super::*;

const LIGHT: Options = Options { fillers: true, repeats: true, asides: false, language: Language::English };
const FULL: Options = Options { asides: true, ..LIGHT };
const AUTO: Options = Options { language: Language::Auto, ..LIGHT };
const OTHER: Options = Options { language: Language::Other, ..LIGHT };

fn check(options: Options, cases: &[(&str, &str)]) {
    for (said, want) in cases {
        assert_eq!(clean(said, &options).text, *want, "said: {said}");
    }
}

fn keeps(options: Options, cases: &[&str]) {
    for said in cases {
        assert_eq!(clean(said, &options).text, *said);
    }
}

#[test]
fn leaves_out_um_and_slips() {
    for options in [LIGHT, AUTO] {
        check(options, &[
            ("Um, hello", "Hello"),
            ("I think, um, we should", "I think we should"),
            ("so. Um. Yes", "so. Yes"),
            ("Um, so I think we should go", "So I think we should go"),
            ("I I want to to go home", "I want to go home"),
            ("I, I think the, the plan is fine", "I think the plan is fine"),
            ("I, uh, I think so", "I think so"),
            ("It's, it’s at the, uh, station", "It's at the station"),
            ("we can uh meet at the the station, umm, at five", "we can meet at the station at five"),
            ("Well, uh, I I don't know", "Well, I don't know"),
            ("once once every every day", "once every day"),
            ("we can go um. Then we eat", "we can go. Then we eat"),
            ("We can go, um. Then we eat", "We can go. Then we eat"),
            ("It is done, um", "It is done"),
            ("put it on the the, uh, table", "put it on the table"),
            ("it it was what what I wanted", "it was what I wanted"),
            ("I saw this this, and that", "I saw this, and that"),
            ("Umm", ""),
            ("th- the plan", "the plan"),
            ("Th- the plan", "The plan"),
            ("I th- think wh-what we we need is b- bread", "I think what we need is bread"),
            ("I-I think the-the plan", "I think the plan"),
            ("I... I think", "I think"),
            ("it was in the in the kitchen", "it was in the kitchen"),
            ("I was, I was going", "I was going"),
            ("I think I think we should go", "I think we should go"),
            ("do you, do you want some", "do you want some"),
            ("But it, it was not", "But it was not"),
            ("you you need this", "you need this"),
            ("So so I was late", "So I was late"),
            ("The client is, is not ready", "The client is not ready"),
            ("Let's, um, let's start", "Let's start"),
            ("one of the one of the tests of the of the app", "one of the one of the tests of the app"),
            ("Um, iPhone sales", "iPhone sales"),
            ("", ""),
        ]);
    }
}

#[test]
fn keeps_correct_english() {
    for options in [LIGHT, AUTO, FULL] {
        keeps(options, &[
            "are you fine?",
            "When I saw it, it was broken",
            "If it matters to you, you should say that, that is all",
            "she had had enough and that that was it",
            "I told you you could go",
            "No, no, it is fine. Okay, okay, wait, wait",
            "no no, bye bye, very very good, ha ha",
            "my great great grandfather drove very very far, far away",
            "different different types of small small things, next next week",
            "Go. Go now",
            "call 5 5 5 and spell B B C, then two two and 1 1",
            "bread, milk, and eggs",
            "Oh, hmm, ah, I see",
            "I went to the ER and then to UM",
            "I went to the er and to err is human, it is 5 mm wide",
            "a win win, etc etc",
            "in 1,000.50 years; (maybe) 3.5%",
            "a uniform and an umbrella",
            "uh-huh, the theme, uh huh, uh oh",
            "what it is is a mess",
            "the word um is a filler",
            "a well-known x-ray, re-read it",
            "new line new paragraph",
            "I know you know, like it or not",
            "He said \"um\" twice",
            "I waited for for a week, log in in the browser, I did this this morning",
            "Rich as he is, he is not happy. Whatever it is it is not good",
            "Life as it is is hard. I love it it makes me happy",
            "it, it was broken",
            "on and on and on, over and over and over",
            "My my! Fill 'er up on D-Day",
            "it was so so good. I know I know",
        ]);
    }
}

#[test]
fn asides_only_between_commas() {
    check(FULL, &[
        ("It was, like, really good", "It was really good"),
        ("You know, I think so", "I think so"),
        ("I mean, we could, you know, go", "We could go"),
        ("It was, sort of, fine", "It was fine"),
        ("It was good, you know.", "It was good."),
    ]);
    keeps(FULL, &[
        "I like it",
        "Do you know, it was, like, twenty people",
        "If you know, you know.",
        "It is good, you know?",
        "you know what I mean, I mean it",
        "this sort of thing",
    ]);
    keeps(LIGHT, &["It was, like, really good, you know, fine"]);
}

#[test]
fn other_languages_keep_their_words() {
    for options in [OTHER, AUTO] {
        keeps(options, &[
            "Um vier Uhr kommt er nach Hause",
            "Er ist nicht da",
            "Er, der nicht da ist",
            "Um, dois, três",
            "Escolha um número",
            "Wir gehen um die Ecke, er auch",
            "nous nous sommes levés et vous vous êtes assis",
            "eu tenho um livro",
            "今天天气很好，我们去公园吧。",
            "今日はいい天気ですね。",
            "मुझे नहीं पता है",
            "Привет, как дела?",
        ]);
        check(options, &[("Das ist ähm nicht gut", "Das ist nicht gut"), ("je suis euh à la maison", "je suis à la maison")]);
    }
}

#[test]
fn off_changes_nothing() {
    let off = Options::from((Cleanup::Off, Some("en")));
    let said = " Um, the the  plan,\n uh ";
    assert_eq!(clean(said, &off).text, said);
    let mut live = LiveText::new(off, vec![]);
    live.push(said);
    assert_eq!(live.finish(), said);
}

#[test]
fn options_from_settings() {
    assert_eq!(Options::from((Cleanup::Light, Some("en-US"))), LIGHT);
    assert_eq!(Options::from((Cleanup::Full, Some("en"))), FULL);
    assert_eq!(Options::from((Cleanup::Light, None)), AUTO);
    assert_eq!(Options::from((Cleanup::Light, Some("de"))), OTHER);
}

fn rule(said: &str, write: &str) -> Replacement {
    Replacement { said: said.into(), write: write.into() }
}

fn rules() -> Vec<Replacement> {
    vec![rule("speak up", "SpeakUp"), rule("speak", "SPEAK"), rule("btw", "by the way"), rule("my e-mail", "a@b.com"), rule("公园", "Park")]
}

/// Pushes `said` in the given pieces and checks the promises on the way.
fn live(options: Options, rules: Vec<Replacement>, start: Start, pieces: &[String]) -> String {
    let mut live = LiveText::new(options, rules).starting(start);
    let mut before = String::new();
    for piece in pieces {
        let now = live.push(piece);
        assert!(now.starts_with(&before), "taken back: {before:?} then {now:?} in {pieces:?}");
        before = now.to_string();
    }
    let whole = live.finish().to_string();
    assert!(whole.starts_with(&before), "taken back at the end: {before:?} then {whole:?} in {pieces:?}");
    assert_eq!(live.heard(), pieces.concat());
    assert_eq!(live.held(), "");
    whole
}

fn letters(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

#[test]
fn replaces_whole_words_live() {
    for (said, want) in [
        ("I use Speak Up, btw", "I use SpeakUp, by the way"),
        ("speak, speaker, bespeak up", "SPEAK, speaker, bespeak up"),
        ("send it to my um email", "send it to my email"),
        ("send it to my e-mail.", "send it to a@b.com."),
        ("we speak um up", "we SpeakUp"),
        ("去公园吧", "去Park吧"),
        ("speak up", "SpeakUp"),
    ] {
        assert_eq!(live(LIGHT, rules(), Start::default(), &letters(said)), want);
    }
    let mut live = LiveText::new(LIGHT, rules());
    assert_eq!(live.push("we speak"), "we ");
    assert_eq!(live.held(), "speak");
    assert_eq!(live.push(" loudly"), "we SPEAK loudly");
}

#[test]
fn shows_letters_at_once() {
    let mut live = LiveText::new(LIGHT, vec![]);
    assert_eq!(live.push("Hello worl"), "Hello worl");
    assert_eq!(live.push("d,"), "Hello world");
    assert_eq!(live.held(), ",");
    assert_eq!(live.push(" u"), "Hello world");
    assert_eq!(live.held(), ", u");
    assert_eq!(live.push("m, yes."), "Hello world, yes.");
    let mut live = LiveText::new(AUTO, vec![]);
    assert_eq!(live.push("今天天气"), "今天天气");
    assert_eq!(live.push("很好，我"), "今天天气很好，我");
}

#[test]
fn fits_the_text_before_the_cursor() {
    for (previous, text, want) in [
        (None, " Hello there", "Hello there"),
        (Some('d'), "Hello there", " hello there"),
        (Some(' '), "Hello there", "Hello there"),
        (Some('.'), "Hello there", " Hello there"),
        (Some('\n'), "Hello", "Hello"),
        (Some('('), "Hello", "Hello"),
        (Some(','), "I think", " I think"),
        (Some('a'), "I'm in", " I'm in"),
        (Some('a'), "NASA is", " NASA is"),
        (Some('a'), "McDonald went", " McDonald went"),
        (Some('a'), "A dog", " a dog"),
        (Some('a'), "Monday, then", " Monday, then"),
        (Some('a'), ", and", ", and"),
        (Some('好'), "Hello", "Hello"),
    ] {
        assert_eq!(join(previous, text), want);
        assert_eq!(live(LIGHT, vec![], Start::after(previous), &letters(text)), want);
    }
}

#[test]
fn marks_show_what_changed() {
    use MarkKind::*;
    let m = |heard: &str, typed: &str| marks(heard, typed).into_iter().map(|m| (m.kind, m.text)).collect::<Vec<_>>();
    let s = |kind, text: &str| (kind, text.to_string());
    assert_eq!(m("um Hello what are you doing uh Are you fine", "Hello what are you doing Are you fine"), [
        s(Removed, "um "), s(Same, "Hello what are you doing"), s(Removed, " uh"), s(Same, " Are you fine")
    ]);
    assert_eq!(m("are you fine", "Are you fine?"), [s(Removed, "a"), s(Added, "A"), s(Same, "re you fine"), s(Added, "?")]);
    assert_eq!(m("I use speak up now", "I use SpeakUp now"), [
        s(Same, "I use"), s(Removed, " speak up"), s(Added, " SpeakUp"), s(Same, " now")
    ]);
    assert_eq!(m("the the plan, um, works", "the plan works"), [
        s(Same, "the"), s(Removed, " the"), s(Same, " plan"), s(Removed, ", um,"), s(Same, " works")
    ]);
    assert_eq!(m("", ""), []);
    assert_eq!(m("um", ""), [s(Removed, "um")]);
    assert_eq!(m("th-the well-known I-I", "the well-known I"), [s(Removed, "th-"), s(Same, "the well-known I"), s(Removed, "-I")]);
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn keys(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == '-').map(|w| cleaner::key(cleaner::split(w).1)).filter(|k| !k.is_empty()).collect()
}

/// However the engine cuts its text, even inside a word, the result is the same and nothing is taken back.
#[test]
fn any_split_gives_the_same_text() {
    let vocabulary = [
        "are", "you", "fine?", "the", "the", "The", "the,", "um", "Um,", "uh", "uh,", "umm.", "Um.", "I", "I", "I,", "I...", "had",
        "go", "go,", "station", "no", "no,", "café", "naïve", "5", "5", "don't", "Hmm,", "then.", "So", "a", "a", "👍", "is", "is",
        "well;", "(maybe)", "it", "it,", "ER", "er", "Er", "umbrella", "them", "1,000.5", "th-", "Th-", "the-the", "th-the", "I-I",
        "the-theme", "—", "-", "you", "know,", "know.", "mean,", "like,", "like", "sort", "of,", "what", "in", "in", "und", "nicht", "er",
        "今天好", "speak", "Speak", "up", "up,", "btw", "think,", "think", "b-", "but", "bu-but", "al-", "a-", "\"um", "um\"", "iPhone", "huh",
        "was", "was,", "to", "it's", "It’s", "that's", "am", "word", "oh", "...", "i", "…", "x-ray", "what-", "wh-", "goPro", "I'm", "İx",
    ];
    let mut dice = Dice(42);
    for round in 0..60_000 {
        let options = [LIGHT, AUTO, FULL, OTHER][round % 4];
        let rules = if round % 3 == 0 { rules() } else { vec![] };
        let start = Start { space: round % 5 == 0, mid_sentence: round % 7 == 0 };
        let spaces = [" ", " ", " ", " ", "  ", "\n"];
        let mut said = String::new();
        for _ in 0..1 + dice.roll(24) {
            said.push_str(vocabulary[dice.roll(vocabulary.len())]);
            said.push_str(spaces[dice.roll(spaces.len())]);
        }
        if dice.roll(2) == 0 {
            said.truncate(said.trim_end().len());
        }
        let whole = live(options, rules.clone(), start, std::slice::from_ref(&said));
        let chars: Vec<char> = said.chars().collect();
        let (mut pieces, mut i) = (Vec::new(), 0);
        while i < chars.len() {
            let end = (i + 1 + dice.roll(7)).min(chars.len());
            pieces.push(chars[i..end].iter().collect::<String>());
            i = end;
        }
        assert_eq!(live(options, rules.clone(), start, &pieces), whole, "{options:?} {said:?}");

        let cleaned = clean(&said, &options);
        if start == Start::default() && rules.is_empty() {
            assert_eq!(cleaned.text, whole);
        }
        let (heard, typed) = (keys(&said), keys(&cleaned.text));
        let mut rest = heard.iter();
        assert!(typed.iter().all(|w| rest.any(|h| h == w)), "{said:?} -> {:?}", cleaned.text);
        assert_eq!(heard.len(), typed.len() + cleaned.removed.iter().map(|r| keys(r).len()).sum::<usize>(), "{said:?} {cleaned:?}");

        let marks = marks(&said, &whole);
        let pick = |not: MarkKind| marks.iter().filter(|m| m.kind != not).map(|m| m.text.as_str()).collect::<String>();
        assert_eq!(pick(MarkKind::Removed), whole);
        assert_eq!(keys(&pick(MarkKind::Added)), heard, "{said:?} {marks:?}");
    }
}
