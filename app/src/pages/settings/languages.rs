//! Names of languages, the way their speakers write them.

/// Code, own name, English name.
const NAMES: &[(&str, &str, &str)] = &[
    ("af", "Afrikaans", "Afrikaans"), ("ar", "العربية", "Arabic"), ("az", "Azərbaycan", "Azerbaijani"),
    ("be", "Беларуская", "Belarusian"), ("bg", "Български", "Bulgarian"), ("bn", "বাংলা", "Bengali"),
    ("bs", "Bosanski", "Bosnian"), ("ca", "Català", "Catalan"), ("cs", "Čeština", "Czech"), ("cy", "Cymraeg", "Welsh"),
    ("da", "Dansk", "Danish"), ("de", "Deutsch", "German"), ("el", "Ελληνικά", "Greek"), ("en", "English", "English"),
    ("es", "Español", "Spanish"), ("et", "Eesti", "Estonian"), ("eu", "Euskara", "Basque"), ("fa", "فارسی", "Persian"),
    ("fi", "Suomi", "Finnish"), ("fr", "Français", "French"), ("ga", "Gaeilge", "Irish"), ("gl", "Galego", "Galician"),
    ("gu", "ગુજરાતી", "Gujarati"), ("he", "עברית", "Hebrew"), ("hi", "हिन्दी", "Hindi"), ("hr", "Hrvatski", "Croatian"),
    ("hu", "Magyar", "Hungarian"), ("hy", "Հայերեն", "Armenian"), ("id", "Indonesia", "Indonesian"),
    ("is", "Íslenska", "Icelandic"), ("it", "Italiano", "Italian"), ("ja", "日本語", "Japanese"),
    ("ka", "ქართული", "Georgian"), ("kk", "Қазақ", "Kazakh"), ("kn", "ಕನ್ನಡ", "Kannada"), ("ko", "한국어", "Korean"),
    ("lt", "Lietuvių", "Lithuanian"), ("lv", "Latviešu", "Latvian"), ("mk", "Македонски", "Macedonian"),
    ("ml", "മലയാളം", "Malayalam"), ("mn", "Монгол", "Mongolian"), ("mr", "मराठी", "Marathi"), ("ms", "Melayu", "Malay"),
    ("mt", "Malti", "Maltese"), ("ne", "नेपाली", "Nepali"), ("nl", "Nederlands", "Dutch"), ("no", "Norsk", "Norwegian"),
    ("pa", "ਪੰਜਾਬੀ", "Punjabi"), ("pl", "Polski", "Polish"), ("pt", "Português", "Portuguese"), ("ro", "Română", "Romanian"),
    ("ru", "Русский", "Russian"), ("sk", "Slovenčina", "Slovak"), ("sl", "Slovenščina", "Slovenian"),
    ("sq", "Shqip", "Albanian"), ("sr", "Српски", "Serbian"), ("sv", "Svenska", "Swedish"), ("sw", "Kiswahili", "Swahili"),
    ("ta", "தமிழ்", "Tamil"), ("te", "తెలుగు", "Telugu"), ("th", "ไทย", "Thai"), ("tl", "Filipino", "Filipino"),
    ("tr", "Türkçe", "Turkish"), ("uk", "Українська", "Ukrainian"), ("ur", "اردو", "Urdu"), ("uz", "Oʻzbek", "Uzbek"),
    ("vi", "Tiếng Việt", "Vietnamese"), ("yue", "粵語", "Cantonese"), ("zh", "中文", "Chinese"),
    ("am", "አማርኛ", "Amharic"), ("as", "অসমীয়া", "Assamese"), ("ba", "Башҡорт", "Bashkir"), ("bo", "བོད་སྐད", "Tibetan"),
    ("br", "Brezhoneg", "Breton"), ("fil", "Filipino", "Filipino"), ("fo", "Føroyskt", "Faroese"), ("ha", "Hausa", "Hausa"),
    ("haw", "ʻŌlelo Hawaiʻi", "Hawaiian"), ("ht", "Kreyòl ayisyen", "Haitian Creole"), ("jv", "Basa Jawa", "Javanese"),
    ("km", "ខ្មែរ", "Khmer"), ("la", "Latina", "Latin"), ("lb", "Lëtzebuergesch", "Luxembourgish"), ("ln", "Lingála", "Lingala"),
    ("lo", "ລາວ", "Lao"), ("mg", "Malagasy", "Malagasy"), ("mi", "Māori", "Maori"), ("my", "မြန်မာ", "Burmese"),
    ("nb", "Norsk bokmål", "Norwegian Bokmål"), ("nn", "Nynorsk", "Norwegian Nynorsk"), ("oc", "Occitan", "Occitan"),
    ("ps", "پښتو", "Pashto"), ("sa", "संस्कृतम्", "Sanskrit"), ("sd", "سنڌي", "Sindhi"), ("si", "සිංහල", "Sinhala"),
    ("sn", "chiShona", "Shona"), ("so", "Soomaali", "Somali"), ("su", "Basa Sunda", "Sundanese"), ("tg", "Тоҷикӣ", "Tajik"),
    ("tk", "Türkmen", "Turkmen"), ("tt", "Татар", "Tatar"), ("yi", "ייִדיש", "Yiddish"), ("yo", "Yorùbá", "Yoruba"),
];

fn find(code: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    NAMES.iter().find(|(c, ..)| *c == code)
}

/// "Deutsch". A code that is not in the list stays a code, which is still better than nothing.
pub fn name(code: &'static str) -> &'static str {
    find(code).map_or(code, |(_, own, _)| own)
}

/// "German", or nothing when that is the same word.
pub fn english(code: &str) -> &'static str {
    find(code).filter(|(_, own, english)| own != english).map_or("", |(_, _, english)| english)
}

/// By the name the list shows first, the way this Mac sorts names in the Finder: "Čeština" with the
/// C's, and other alphabets after the Latin one.
pub fn sorted(codes: &[&'static str]) -> Vec<&'static str> {
    use objc2_foundation::NSString;
    let mut named: Vec<_> = codes.iter().map(|code| (*code, NSString::from_str(name(code)))).collect();
    named.sort_by(|(_, a), (_, b)| a.localizedStandardCompare(b).into());
    named.into_iter().map(|(code, _)| code).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use speakup_core::catalog::CATALOG;

    #[test]
    fn every_language_of_every_model_has_a_name() {
        for code in CATALOG.iter().flat_map(|model| model.languages) {
            assert!(find(code).is_some(), "{code} has no name");
        }
        assert_eq!((name("de"), english("de")), ("Deutsch", "German"));
        assert_eq!((name("en"), english("en")), ("English", ""));
        assert_eq!(sorted(&["fr", "zh", "de", "cs", "en", "ar", "nl"]), ["cs", "de", "en", "fr", "nl", "ar", "zh"]);
    }
}
