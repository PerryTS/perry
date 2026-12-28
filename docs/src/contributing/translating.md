# Translating the docs

For translators, and for maintainers who refresh the translations. The English pages in
`docs/src/` are the source; each language has one gettext file, `docs/po/<lang>.po`.
The languages are listed in `docs/theme/language-switcher.js`.

To improve a language, for example German:

1. Open `docs/po/de.po`.
2. Fill an empty `msgstr ""`, or correct one. Never change a `msgid`.
3. Run `./docs/i18n.sh build de` and open `docs/book/de/introduction.html`.
4. Open a pull request. A partial translation is welcome: what is missing shows in
   English.

Most of the text was translated by a machine and no native speaker has read it, so a
filled `msgstr` can still be wrong.

- Keep bold text, links and code as they are. Translate only the comments of a code
  block.
- `#, fuzzy` means that the English text changed after the translation. Correct the
  translation and remove that line.
- When a person has reviewed the file, update `PO-Revision-Date` and `Last-Translator`.
  Do not replace reviewed text with machine output.

## Add a language

```bash
./docs/i18n.sh add pt-BR
./docs/i18n.sh build pt-BR
```

Use a [BCP 47](https://en.wikipedia.org/wiki/IETF_language_tag) code. Then add the
language to `LANGS` in `docs/theme/language-switcher.js`. The deploy workflow finds the
new file by itself.

## Refresh after the English text changed

A pull request that changes English pages does not have to do this. The deploy workflow
does check it, so do it before a release:

```bash
./docs/i18n.sh extract     # writes docs/po/messages.pot from docs/src/
./docs/i18n.sh sync        # merges it into every docs/po/<lang>.po
for catalog in docs/po/*.po; do
  msgfmt --check --check-format --output-file=/dev/null "$catalog"
done
./docs/i18n.sh build-all
```

`sync` keeps the translations, adds new texts empty and marks changed ones as fuzzy.
Commit `messages.pot` and every changed `.po` file. Keep the source locations in them:
translators use them to find the context.

The versions of mdBook, mdbook-i18n-helpers and gettext are pinned in
`docs/i18n-toolchain.env`, and the script refuses others, because another gettext wraps
thousands of lines in a different way:

```sh
source docs/i18n-toolchain.env
cargo install mdbook --locked --version "$MDBOOK_VERSION"
cargo install mdbook-i18n-helpers --locked --version "$MDBOOK_I18N_VERSION"
msgmerge --version
```

Ubuntu 24.04 has the right gettext. On another system, install that version in its own
directory and put it first on `PATH`. Change a pinned version in a commit of its own,
with all files regenerated.
