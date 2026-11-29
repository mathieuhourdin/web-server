# Handwriting transcription playground

This playground benchmarks image-to-text pipelines against a small, reviewed dataset of journal
pages. It is deliberately independent from the database and production trace-import flow: an
experiment reads local files and writes a reproducible report.

## Dataset

Put source images in `dataset/images/` and manually verified transcriptions in
`dataset/ground_truth/`. Images are ignored by Git because they may contain private journal data;
ground-truth text is ignored too unless you deliberately change `.gitignore` for a safe fixture.

Add one manifest entry per trace. A case may contain several page images, in reading order:

```json
{
  "id": "french-entry-001",
  "images": ["images/french-entry-001-p1.jpg", "images/french-entry-001-p2.jpg"],
  "expected_text": "ground_truth/french-entry-001.txt",
  "language": "fr",
  "notes": ["cursive", "crossed-out words"]
}
```

The ground truth should preserve paragraph breaks, punctuation, spelling mistakes, and visible
corrections. Do not silently improve the author's writing.

Validate the dataset before running paid pipelines:

```sh
cargo run --bin handwriting_playground -- validate
```

## Pipelines

Run the built-in OpenAI vision pipeline:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline openai_vision \
  --model gpt-4.1-mini-2025-04-14
```

To ask the model to expose uncertain readings and plausible alternatives:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline openai_vision \
  --model gpt-5.6 \
  --output-mode confidence
```

Confidence runs still save the model's best complete transcription as `<case-id>.txt`. Their report
also contains an `uncertainties` array with the page, chosen reading, surrounding context,
confidence level, alternatives, and reason.

Run Google Enterprise Document OCR using the locally authenticated `gcloud` session:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline google_document_ai \
  --google-project ppdc-infra \
  --google-location eu \
  --google-processor-id 5ee76a26ba761b5b \
  --confidence-threshold 0.8
```

Google reports include every OCR word with its confidence and normalized page polygon. Words below
the selected threshold are copied into `uncertainties`. The estimated cost uses the published list
price of $1.50 per 1,000 pages and does not apply monthly free-tier consumption.

Run the hybrid pipeline, where GPT receives both the original images and Google's OCR evidence:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline google_then_openai \
  --model gpt-4.1-mini-2025-04-14 \
  --google-project ppdc-infra \
  --google-location eu \
  --google-processor-id 5ee76a26ba761b5b
```

The final transcription comes from GPT, while the report retains Google's low-confidence words and
polygons. Latency and estimated cost include both calls.

For an independent comparison without allowing OCR to influence GPT, use `parallel_consensus`:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline parallel_consensus \
  --model gpt-4.1-mini-2025-04-14 \
  --google-project ppdc-infra \
  --google-location eu \
  --google-processor-id 5ee76a26ba761b5b
```

GPT remains the final transcription. The report adds `disagreements` for low-confidence Google
tokens that do not occur as the same word in GPT's output, alongside the Google polygons.

For a final judge that sees both independent candidates, use `candidate_adjudication`. Google OCR
and GPT-4.1 run in parallel; GPT-5.6 then receives both candidates and the original images and
chooses the best-supported reading:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline candidate_adjudication \
  --base-model gpt-4.1-mini-2025-04-14 \
  --model gpt-5.6 \
  --google-project ppdc-infra \
  --google-location eu \
  --google-processor-id 5ee76a26ba761b5b
```

This is the most expensive experiment: Google OCR + GPT-4.1 + GPT-5.6. The report separates the
final judge transcription from the OCR polygons and candidate disagreements.

It reads `OPENAI_API_KEY` and optionally `OPENAI_API_BASE_URL` and `HANDWRITING_MODEL`. Requests use
`store: false`. The prompt can be changed with `--prompt PATH`, which makes prompt variants easy to
compare.

To score output from Tesseract, Google Vision, another LLM, or a future script, put one UTF-8 file
named `<case-id>.txt` in a directory and run:

```sh
cargo run --bin handwriting_playground -- run \
  --pipeline directory \
  --predictions /path/to/predictions
```

Every run gets its own folder under `results/`, containing predictions and `report.json`. Reports
include character error rate (CER), word error rate (WER), normalized exact match, latency, and
provider token counts and an estimated USD cost when pricing is known. Cost is calculated from the
API token usage and the hardcoded model-price map; it is an estimate, not an invoice. Lower CER and
WER are better. Review predictions manually as well: these metrics cannot tell whether layout,
crossed-out text, dates, or paragraph boundaries were transcribed appropriately. A case with an
empty ground-truth file can still be transcribed, but is marked as unscored until its verified
transcription is filled in.

## Adding a native pipeline

Implement `TranscriptionPipeline` in `src/bin/handwriting_playground.rs`, add it to the CLI match,
and return text plus timing/cost signals. Keep preprocessing as a distinct pipeline variant so its
effect is measurable—for example `openai_vision_raw` versus `openai_vision_deskewed`.
