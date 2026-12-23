# Translation tools

`liminal i18n` extracts the translatable texts of the shell and keeps the language files in `translations/` up to date.

```bash
liminal i18n status            # Show the number of keys per language
liminal i18n extract           # Extract translatable texts to a temporary file
liminal i18n update            # Add missing keys and remove extra ones, in every language
liminal i18n update -l zh_CN   # Same, for one language (creates the file if it's new)
liminal i18n clean             # Remove unused keys
liminal i18n sync              # Give every language the same keys as en_US
```

Options:

- `-l`, `--lang LANG`: language to process
- `-t`, `--trans-dir DIR`: translation files directory
- `-s`, `--source-dir DIR`: source code directory
- `-y`, `--yes`: don't ask for confirmation

## Recognized texts

```qml
Translation.tr("Hello, world!")
Translation.tr('Hello, world!')
Translation.tr(`Hello, world!`)
Translation.tr("Line 1\nLine 2")
Translation.tr("Say \"Hello\"")
Translation.tr("Hello, %1!").arg(name)
```

The texts that `liminal` itself translates, `tr("…")` in its Rust code, are included in the program when it is built.

Add `/*keep*/` at the end of a translated value to stop `update` and `clean` from removing its key, in every language. It is for the keys that are built at run time, such as the descriptions of the shortcuts.
