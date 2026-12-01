DELETE FROM atlas_dimension_pairs p USING (VALUES
    ('emotional_load', 'build', 9),
    ('emotional_load', 'validation', 9),
    ('contentment', 'build', 3),
    ('contentment', 'validation', 3),
    ('insight', 'build', 3),
    ('insight', 'validation', 3),
    ('doubt', 'build', 3),
    ('doubt', 'validation', 3),
    ('past', 'build', 5),
    ('past', 'validation', 4),
    ('narrative', 'build', 5),
    ('narrative', 'validation', 4),
    ('accomplishment', 'build', 3),
    ('accomplishment', 'validation', 3)
) AS b(dimension_id, purpose, served)
WHERE p.dimension_id = b.dimension_id AND p.purpose = b.purpose AND p.position > b.served;
