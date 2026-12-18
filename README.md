# SpeakUp

**I'm not paying $15 a month for Wispr Flow.** 😏

So I built my own. Hold a key, talk, and the words type themselves into any app
on your Mac.

![SpeakUp](docs/main-window.png)

| | Wispr Flow Pro | SpeakUp |
|---|---|---|
| Price | $15 a month | $0, forever |
| Price after a year | $180 | still $0 |
| Your voice | goes to their cloud | never leaves your Mac |
| New words glow | no idea, didn't pay to find out | yes ✨ |

## Get it

**[Download SpeakUp for Mac](https://github.com/seeksuperintelligence/speakup/releases/latest/download/SpeakUp.zip)**
(Apple silicon, macOS 14 or newer)

Unzip it and drag it into Applications. I'm not paying Apple $99 a year
either, so macOS will refuse to open it the first time. Go to System Settings →
Privacy & Security and click **Open Anyway**. Only once.

Or build it yourself with [Rust](https://rustup.rs):

```sh
scripts/bundle.sh && scripts/install.sh
```

Pick a model, click into any text box, hold **Right Option** and talk.

It removes your "um"s and never changes your words. Five free models, a
history, white and dark mode. It only goes online to download a model.

That's it. Go spend the $15 on coffee. ☕
