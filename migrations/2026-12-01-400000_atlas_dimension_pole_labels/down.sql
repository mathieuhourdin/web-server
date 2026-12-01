ALTER TABLE atlas_dimensions
    DROP CONSTRAINT atlas_dimensions_pole_labels_check,
    DROP COLUMN low_label,
    DROP COLUMN high_label;
