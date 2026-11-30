DEFINE FIELD OVERWRITE browser ON session TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE operating_system ON session TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE device_type ON session TYPE option<string> ASSERT type::is_none($value) OR $value IN ['desktop', 'mobile', 'tablet'] PERMISSIONS FULL;
