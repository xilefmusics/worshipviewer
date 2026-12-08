DEFINE FIELD OVERWRITE track ON song TYPE none | object PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.id ON song TYPE string ASSERT string::len($value) > 0 PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.format ON song TYPE string ASSERT $value INSIDE ['mp3'] PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.offset_samples ON song TYPE int ASSERT $value >= 0 PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.sample_rate_hz ON song TYPE int ASSERT $value > 0 PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.byte_length ON song TYPE int ASSERT $value > 0 PERMISSIONS FULL;
DEFINE FIELD OVERWRITE track.etag ON song TYPE string ASSERT string::len($value) > 0 PERMISSIONS FULL;
