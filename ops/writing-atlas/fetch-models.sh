#!/usr/bin/env bash
set -euo pipefail
umask 022

models_dir="${1:?Usage: fetch-models.sh /absolute/model-directory}"
[[ "$models_dir" = /* ]]
install -d -m 0755 "$models_dir"

fetch() {
    local repo=$1 revision=$2 destination=$3 weight=$4 checksum=$5
    shift 5
    install -d -m 0755 "$destination"
    local file
    for file in "$@" "$weight"; do
        if [[ ! -s "$destination/$file" ]]; then
            printf 'Downloading %s/%s\n' "$repo" "$file"
            curl -fsSL --retry 3 --retry-delay 3 --connect-timeout 15 --max-time 900 \
                --limit-rate 10M -o "$destination/$file.part" \
                "https://huggingface.co/$repo/resolve/$revision/$file?download=true"
            if [[ "$file" = "$weight" ]]; then
                printf '%s  %s\n' "$checksum" "$destination/$file.part" | sha256sum -c -
            fi
            mv -- "$destination/$file.part" "$destination/$file"
        fi
    done
    printf '%s  %s\n' "$checksum" "$destination/$weight" | sha256sum -c -
}

fetch BAAI/bge-m3 5617a9f61b028005a4858fdac845db406aefb181 "$models_dir/bge-m3-5617a9f" \
    pytorch_model.bin b5e0ce3470abf5ef3831aa1bd5553b486803e83251590ab7ff35a117cf6aad38 \
    config.json config_sentence_transformers.json modules.json sentence_bert_config.json \
    tokenizer.json tokenizer_config.json special_tokens_map.json sentencepiece.bpe.model

# The upstream model stores pooling settings in this subdirectory.
pooling_dir="$models_dir/bge-m3-5617a9f/1_Pooling"
install -d -m 0755 "$pooling_dir"
if [[ ! -s "$pooling_dir/config.json" ]]; then
    curl -fsSL --retry 3 --connect-timeout 15 --max-time 60 \
        -o "$pooling_dir/config.json.part" \
        'https://huggingface.co/BAAI/bge-m3/resolve/5617a9f61b028005a4858fdac845db406aefb181/1_Pooling/config.json'
    mv -- "$pooling_dir/config.json.part" "$pooling_dir/config.json"
fi

fetch Qwen/Qwen3-0.6B c1899de289a04d12100db370d81485cdf75e47ca "$models_dir/qwen3-0.6b-c1899de" \
    model.safetensors f47f71177f32bcd101b7573ec9171e6a57f4f4d31148d38e382306f42996874b \
    config.json generation_config.json tokenizer.json tokenizer_config.json
