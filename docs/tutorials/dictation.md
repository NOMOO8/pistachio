# Talking instead of typing

Dictate your messages. A model on this computer turns your speech into text, so **nothing you
say leaves it**: no audio is sent anywhere, to Pistachio or anyone else.

## Set it up

1. Click the microphone button at the right of the message box.
2. The first time, Pistachio offers the speech models. Pick one:

   | Model | Download | Languages | Speed |
   |---|---|---|---|
   | Parakeet Ultra (recommended) | 671 MB | 25 European languages, incl. English | very fast |
   | Whisper large-v3 turbo | 1.0 GB | about 99 languages | slower |
   | Whisper small | 375 MB | about 99 languages | fast |
   | Moonshine v2 | 141 MB | English only | fastest |

   Parakeet is the best start if you speak a European language. For other languages, choose
   Whisper. Moonshine is the smallest, for English only.

3. The download asks first and shows its files and sizes. It runs in the background; the × beside
   its bar cancels it.

```{image} /_static/screenshots/speech-models-light.webp
:class: shot only-light
:alt: The speech models
```

```{image} /_static/screenshots/speech-models-dark.webp
:class: shot only-dark
:alt: The speech models
```

You can download, switch or remove models later under
[Settings → Speech to text](../settings/speech-to-text.md).

## Dictate

Click the microphone, or press ⌘⇧Space (Ctrl+Shift+Space on Linux and Windows) in the message box:

- **Hold** the keys to talk, and let go to keep the text.
- Or **tap** to start and tap again to stop.

While you speak, the text appears greyed out and keeps improving. When you stop talking, press
Enter or press stop, it becomes normal text, ready to edit before you send it. **Esc** throws it
away.

Pauses are found by how speech sounds, not how loud it is, so soft speech counts and a fan or
typing doesn't.

## Make it fit how you talk

Under [Dictation](../settings/speech-to-text.md#dictation) in Settings → Speech to text:

Stop listening
: Dictation ends by itself after 1.5, 2.5 (the default) or 4 seconds of silence, or only when you
  press stop. Choose a longer pause if it cuts you off while you think.

Language (Whisper)
: Whisper is more accurate when told your language. Parakeet works it out itself.

:::{tip}
Dictation is quickest for long requests: describing a bug, explaining what a feature should do,
or giving feedback on a change. Talk it through as you would to a colleague, then tidy the text
before you send it.
:::

**Back to:** [Getting started](getting-started.md).
