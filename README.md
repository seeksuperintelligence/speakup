# SpeakUp

SpeakUp is a dictation app for macOS. Hold a key, talk, and the words appear
where your cursor is, in any app. The speech is turned into text on your Mac.

![The main window, on the Models page](docs/main-window.png)

## Build

You need a Mac with macOS 14 or newer and Rust (install it with
[rustup](https://rustup.rs)). The app is written in Rust with GPUI.

```sh
scripts/bundle.sh
```

This builds a release version and puts it in `dist/SpeakUp.app`, signed with
your Apple Development certificate if you have one. Without one it is signed for
your Mac only, and macOS asks for the microphone and typing permissions again
after each build.

To check the code and run the tests:

```sh
cargo check
cargo test
```

## Install

```sh
scripts/install.sh
```

This copies `dist/SpeakUp.app` into `~/Applications`, replaces the old copy,
and opens it. Your settings, models and history stay where they are.

## Use

1. Open SpeakUp, download a model on the Models page, and allow the microphone
   and typing when macOS asks.
2. Click in a text field in any app.
3. Hold Right Option and talk. Let go when you are done.

The words are typed at the cursor, as you speak when the model can do that. If
there is no text field, the words go to the clipboard instead and the pill
says to press Command V. Password fields get nothing typed and nothing saved.

In Settings you can change the shortcut, switch from "hold" to "press once to
start, press again to stop", pick a microphone and a language, add names and
special words, and set how much of your history to keep. Light cleanup removes
"um" and words said twice. It never swaps one word for another.

Command plus and Command minus zoom the window.

## Choose a model

The Models page lists the speech models. Click Download on one, then Use. You
can download several and switch between them any time.

| Model | Size | Good for |
|---|---|---|
| Parakeet Unified | 477 MB | English, types while you speak (the default) |
| Cohere Nano | 528 MB | Quick, 14 languages |
| Nemotron Unified | 740 MB | 25 languages, types while you speak |
| Whisper Turbo | 886 MB | 100 languages |
| Cohere Large | 1.4 GB | The fewest mistakes, 14 languages |

Models that do not type while you speak show the whole text a moment after you
let go. That wait was measured as the median over short clips on one Mac (an
M3 Pro), from the end of speech to the finished text: Parakeet Unified 289 ms,
Cohere Nano 105 ms, Nemotron Unified 294 ms, Whisper Turbo 1351 ms, Cohere
Large 367 ms. Other Macs and longer sentences will differ.

## Where your data lives

Everything is in `~/Library/Application Support/SpeakUp/`:

- `settings.json`: your choices
- `history.jsonl`: what you dictated (you choose how many to keep)
- `window.json`: the size of the window
- `models/`: the downloaded models
- `speakup.log`: a small log for when something breaks. It never holds anything you said.

Set `SPEAKUP_DATA_DIR` to use another folder, for example for tests.

## Privacy

Your voice and your text stay on your Mac. The microphone sound is processed by
the model on your Mac and is not saved. The only network use is downloading
model files from Hugging Face, when you press Download. That request carries no
cookies and no account, only the name and version of the app. The code has no
other network calls, no analytics and no update check.
