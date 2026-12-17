# What is in here

`silero-vad.gguf.model` is Silero VAD 6.2 by the Silero Team, the small model that tells speech from everything else.
Source: https://github.com/snakers4/silero-vad (pypi silero-vad 6.2.3), converted to GGUF by the transcribe.cpp project.
License: MIT, Copyright (c) 2020-present Silero Team.

It is compiled into the app and written to disk once, because transcribe.cpp only reads models from files.
The ending keeps it out of the `*.gguf` rule in `.gitignore`.
