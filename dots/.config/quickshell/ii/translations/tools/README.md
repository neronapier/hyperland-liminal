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

## The twelve machine-translated languages

Spanish (`es_MX`) and English (`en_US`) are written together with the interface. The rest (`de fr he id it ja pt_BR ru tr uk vi zh_CN`) are complete, but they are machine translations that no native speaker has reviewed. Settings › Language says so when one of them is in use (`Translation.automatic`). Corrections by native speakers win over any rule below.

A key that is missing in one language is shown in English, so new texts never break anything. To translate what others have added:

1. `liminal i18n status` counts the keys of each language. The keys that a file lacks, with their Spanish, which is often clearer than the English:

   ```bash
   jq -n --slurpfile es es_MX.json --slurpfile de de_DE.json \
     '$es[0] | with_entries(select(.key as $k | $de[0] | has($k) | not))'
   ```

2. Look in the QML at where the text is used: the same English word can be a verb or a noun, and a button needs a short one.
3. Add the keys to the file, without reordering it. Keep `%1`, `\n`, HTML tags, commands, paths and names as they are. Do not use `update`, which would fill in the missing ones with English.
   In Hebrew everything is mirrored, so a text that names a side says the one where it is seen: «Left panel» is the right one there.
4. Remove the keys that `es_MX.json` no longer has.
5. `cargo test i18n` in `rust/` checks that no translation loses or invents marks, tags or line breaks.

`Liminal OS (LTS kernel)` and the names in quotes of entries of the boot menu stay in English: that is how the menu shows them.

Texts outside these files:

| Where | What | Languages |
| --- | --- | --- |
| `os/setup/src/texts/<lang>.txt` | Plan, warnings and errors of the installer | All. A test checks that every file has the same lines |
| `rust/src/util/errors/<lang>.txt` | Errors of `liminal`, from Spanish | `en` has them all; the others, the frequent ones |
| `packages/liminal-os/raiz/usr/share/sddm/themes/umbra/Strings.qml` | Login screen | All |
| `Name[xx]` in `packages/**/*.desktop` | Names of the programs | All |

### Terms

| | workspace | desktop | Settings | trash | backup | driver | shortcut | form of address |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| de | Arbeitsbereich | Desktop | Einstellungen | Papierkorb | Datensicherung | Treiber | Tastenkürzel | du, „ “ |
| fr | espace de travail | bureau | Paramètres | corbeille | sauvegarde | pilote | raccourci | vous, « » with hard spaces |
| he | שטח עבודה | שולחן עבודה | הגדרות | אשפה | גיבוי | מנהל התקן | קיצור מקשים | masculine imperative, ״ ״ |
| id | ruang kerja | desktop | Pengaturan | Sampah | cadangan | driver | pintasan | Anda, “ ” |
| it | spazio di lavoro | scrivania | Impostazioni | cestino | backup | driver | scorciatoia | tu, « » |
| ja | ワークスペース | デスクトップ | 設定 | ゴミ箱 | バックアップ | ドライバー | ショートカット | です・ます, 「 」 |
| pt_BR | espaço de trabalho | área de trabalho | Configurações | lixeira | backup | driver | atalho | você, “ ” |
| ru | рабочее пространство | рабочий стол | Настройки | корзина | резервная копия | драйвер | сочетание клавиш | вы, « » |
| tr | çalışma alanı | masaüstü | Ayarlar | çöp kutusu | yedek | sürücü | kısayol | siz, “ ” |
| uk | робочий простір | стільниця | Параметри | смітник | резервна копія | драйвер | скорочення | ви, « », ’ |
| vi | không gian làm việc | màn hình nền | Cài đặt | thùng rác | sao lưu | trình điều khiển | phím tắt | bạn, “ ” |
| zh_CN | 工作区 | 桌面 | 设置 | 回收站 | 备份 | 驱动程序 | 快捷键 | 你, “ ” |

- Hebrew: a text that starts with `%1` or a Latin word needs an invisible U+200F before it. Without it, Qt aligns it to the left. `%1` goes between U+2066 and U+2069 (also invisible), so that «38.6 GB» keeps its order; copy them from another text. The windows are mirrored (`Translation.rightToLeft`); the panels, the calculator keys and the files are not.
- Turkish: no suffixes on `%1`, because they depend on its vowels. Percentages go before the number: `%%1`.
- Russian and Ukrainian: no nouns that must agree with the number in `%1`; “Damaged sectors: %1” rather than “%1 damaged sectors”.
