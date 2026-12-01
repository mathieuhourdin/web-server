-- Names of the two ends of a bipolar dimension, so a client can draw it as a
-- scale without parsing the label: low_label is the side scoring 0 (the
-- neutral_text sentences, pole B), high_label the side scoring 1 (clear_text,
-- pole A). Required for bipolar dimensions, absent for unipolar ones.

ALTER TABLE atlas_dimensions
    ADD COLUMN low_label text CHECK (btrim(low_label) <> ''),
    ADD COLUMN high_label text CHECK (btrim(high_label) <> '');

UPDATE atlas_dimensions d SET low_label = v.low, high_label = v.high FROM (VALUES
    ('narrative', 'Reflecting on events', 'Recounting events'),
    ('valence', 'Low mood', 'Upbeat mood'),
    ('list_notes', 'Flowing prose', 'Notes and lists'),
    ('self_view', 'Harsh towards oneself', 'Kind towards oneself')
) AS v(id, low, high)
WHERE d.id = v.id;

ALTER TABLE atlas_dimensions ADD CONSTRAINT atlas_dimensions_pole_labels_check
    CHECK ((kind = 'bipolar') = (low_label IS NOT NULL)
       AND (kind = 'bipolar') = (high_label IS NOT NULL));
