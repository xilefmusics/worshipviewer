DEFINE FIELD OVERWRITE track.offset_samples ON song TYPE int PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.first_section_offset_beats ON song TYPE int DEFAULT 0 PERMISSIONS FULL;
UPDATE song SET track.first_section_offset_beats = 0 WHERE track != NONE AND track.first_section_offset_beats = NONE;
