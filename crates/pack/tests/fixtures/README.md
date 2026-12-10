# Importer fixtures

Trimmed copies of real Kaikki (wiktextract) lines, dump enwiktionary 2026-10-01. They were cut with `jq`: `etymology_*`, `categories`, `descendants`, `derived`, `related`, `wikipedia`, audio-only `sounds`, quotations and non-French translations are removed; every field the importer reads is kept unchanged.

- `en.jsonl`: "run" from the per-language big file (noun, adjective, two verb lines; the second verb line is the real form-of stub "past participle of rin"). Sense-level translations, top-level translations with `_dis1`, `senses[].id`.
- `fr.jsonl`: "courir", "maison" (noun and adjective), "course" from the older per-word pages (flat format, see below) and "passer" (verb, a gloss "to run" with a translated example) from the big-file prefix.

## Synthetic lines (not real data)

- `en.jsonl`, last line: **"runned"**, a hand-written form-of stub (`nonstandard past of run`). The sampled English data holds no stub whose lemma is in the fixtures, and the stub-to-lemma resolution needs one.

- `en.jsonl`, final line: **"plinth"**, a hand-written noun with one plural form and no translations. It checks that slim builds (the default) drop headwords without translation rows and that `--full` keeps them.

- `en.jsonl`, "plinth": also carries one hand-written `sounds[]` audio object (`En-us-plinth.ogg`, URLs built like the real ones) so that slimming can be shown to delete audio rows of dropped headwords.

Audio: "dictionary" (English noun, appended, trimmed from the real big-file line: IPA objects plus two real recordings, `En-uk-dictionary.ogg` tagged Received-Pronunciation and `En-us-dictionary.ogg` tagged California) and "gratis" (French adverb, appended, four real Lingua Libre recordings tagged France) come from the 2026-10 dump. They cover accent mapping by tag and by file-name prefix, and the French cap of 3.

Everything else is real.

## Per-word pages vs the big file (French)

Compared on the French per-word pages and `fr_prefix50M.jsonl`: `word`, `pos`, `lang_code`, `head_templates[].expansion`, `forms[]` (`form`, `tags`, `source`), `sounds[].ipa/tags`, and `senses[]` (`glosses`, `tags`, `raw_tags`, `topics`, `qualifier`, `examples[]`) have the same shape. The big file adds `senses[].id`, `head_nr` on forms and senses, sense-level `translations`/`synonyms` with `_dis1`, `senses[].senseid` and `info_templates`; none of those matter for French. In the per-word pages an example carries both `english` and `translation` (equal); in the big file some carry only `translation`, so the importer reads either.

## Tatoeba (`tatoeba/`)

Real rows of the 2026-12-05 Tatoeba exports (CC BY 2.0 FR, authors kept as exported; `\N` authors are real). 50 pairs picked at random from the full links file: ten run/courir pairs, four run/passer, twelve run with no matching French translation in the fixtures, eight courir without "run", six maison/house, four passer, four unrelated and two pairs over 200 characters (skipped by the importer). Files are the decompressed `eng-fra_links.tsv`, `eng_sentences_detailed.tsv` and `fra_sentences_detailed.tsv`, subsets only.
