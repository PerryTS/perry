# Translating your app

Perry puts the translations of your texts into the program and shows the ones for the language of the user. You
write the texts in one language in the code; each other language is a JSON file.

```typescript
{{#include ../../examples/i18n/snippets.ts:interp-explicit-t}}
```

In a [`perry/ui`](../ui/overview.md) app you do not need `t()` for the texts of widgets such as `Text` and
`Button`: they are translated by themselves.

## Set it up

1. Name the languages in `perry.toml`:

   ```toml
   [i18n]
   locales = ["en", "de"]
   default_locale = "en"
   ```

2. Collect the texts of your code. This makes or completes `locales/en.json` and `locales/de.json`:

   ```bash
   perry i18n extract src/main.ts
   ```

3. Fill in the empty texts:

   ```json
   {
     "Next": "Weiter",
     "Hello, {name}!": "Hallo, {name}!"
   }
   ```

4. Compile as usual. The build warns about texts that are missing in a language or no longer used.

`extract` finds texts in quotes inside `t`, `Text`, `Button`, `Label`, `TextField`, `TextArea`, `SecureField`,
`Tab`, `NavigationTitle`, `SectionHeader` and `Alert`. It does not find a text that the program puts
together.

## Values in a text

```typescript
{{#include ../../examples/i18n/snippets.ts:interp-params}}
```

If a value is missing in the call, the user sees `{name}`. If a translation is missing, the user sees the text
of the default language.

## One or many {#plurals}

Give one text for each form of the language, with `.zero`, `.one`, `.two`, `.few`, `.many` or `.other` at the
end of the key:

```json
{
  "You have {count} items.one": "Du hast {count} Artikel.",
  "You have {count} items.other": "Du hast {count} Artikel."
}
```

In the code, write the key without the ending:

```typescript
{{#include ../../examples/i18n/snippets.ts:interp-plural}}
```

The first `{…}` in the key decides the form. English and German need `.one` and `.other`; Polish and Russian also
need `.few` and `.many`; Japanese and Chinese need only `.other`. A form that you do not give uses `.other`.

## Money, numbers and dates {#formats}

Wrap a value, and it is written the way the language does it:

```typescript
{{#include ../../examples/i18n/snippets.ts:format-currency}}
```

| Function | English | German |
|---|---|---|
| `Currency(23.1)` | `$23.10` | `23,10 €` |
| `Percent(0.15)` | `15%` | `15 %` |
| `FormatNumber(1234567.89)` | `1,234,567.89` | `1.234.567,89` |
| `ShortDate(ms)` | `3/22/2030` | `22.03.2030` |
| `LongDate(ms)` | `March 22, 2030` | `22. März 2030` |
| `FormatTime(ms)` | `3:45 PM` | `15:45` |
| `Raw(12345)` | `12345` | `12345` |

Dates are given in milliseconds, as from `Date.now()`. `LongDate` has month names in only some languages: French
gets `22. mars 2030`.

`Currency` takes the usual currency of the language. To choose another one:

```toml
[i18n.currencies]
en = "GBP"
de = "EUR"
```

## Which language is shown

The program decides when it starts, and it cannot change later. It looks at `LANGUAGE`, `LC_ALL`,
`LC_MESSAGES` and `LANG` first, on every system, so `LANG=de_DE.UTF-8 ./myapp` tests the German texts. Without
them it asks the system. `de_DE` also finds `de`; if nothing fits, the default language is used.

If the wrong language appears, start the program with `PERRY_I18N_DEBUG=1`. It writes what it found to
`i18n-debug.log` in the `Documents` folder.

For iOS, macOS and Android apps Perry also writes the texts as files of the system, `Localizable.strings` and
`strings.xml`.
