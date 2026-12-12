FROM rust:1.98.1-bookworm AS rust-builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends libpq-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY doc ./doc
COPY public/assets ./public/assets
RUN cargo build --release --locked --bin process_writing_atlas

FROM python:3.12-slim-bookworm AS python-deps
ENV VIRTUAL_ENV=/opt/atlas
COPY workers/writing_atlas/requirements.txt /tmp/requirements.txt
# Install the CPU wheel first; the PyPI default on Linux may pull GPU libraries.
RUN python -m venv "$VIRTUAL_ENV" \
    && "$VIRTUAL_ENV/bin/pip" install --no-cache-dir --index-url https://download.pytorch.org/whl/cpu torch==2.15.0 \
    && "$VIRTUAL_ENV/bin/pip" install --no-cache-dir -r /tmp/requirements.txt

FROM python:3.12-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends libpq5 libgomp1 ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rust-builder /app/target/release/process_writing_atlas /usr/local/bin/process_writing_atlas
COPY --from=python-deps /opt/atlas /opt/atlas
COPY workers/writing_atlas/compute.py workers/writing_atlas/describe.py workers/writing_atlas/episodes.py workers/writing_atlas/group_labels.py workers/writing_atlas/worker.py /opt/writing-atlas/
COPY workers/writing_atlas/query_server.py /opt/writing-atlas/query_server.py
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/process_writing_atlas"]
