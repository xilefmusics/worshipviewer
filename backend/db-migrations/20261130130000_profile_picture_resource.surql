DEFINE TABLE OVERWRITE profile_picture TYPE NORMAL SCHEMAFULL PERMISSIONS NONE;

DEFINE FIELD OVERWRITE owner ON profile_picture TYPE record<user> ASSERT $value != NONE PERMISSIONS FULL;
DEFINE FIELD OVERWRITE uploaded_file_key ON profile_picture TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE uploaded_content_type ON profile_picture TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE uploaded_width ON profile_picture TYPE option<int> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE uploaded_height ON profile_picture TYPE option<int> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE uploaded_is_legacy ON profile_picture TYPE bool VALUE $value ?? $before ?? false PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_file_key ON profile_picture TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_content_type ON profile_picture TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_width ON profile_picture TYPE option<int> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_height ON profile_picture TYPE option<int> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_is_legacy ON profile_picture TYPE bool VALUE $value ?? $before ?? false PERMISSIONS FULL;
DEFINE FIELD OVERWRITE oauth_picture_url ON profile_picture TYPE option<string> PERMISSIONS FULL;

DEFINE INDEX OVERWRITE profile_picture_owner_unique ON profile_picture FIELDS owner UNIQUE CONCURRENTLY;

DEFINE FIELD OVERWRITE has_profile_picture ON user TYPE bool VALUE $value ?? $before ?? false PERMISSIONS FULL;
DEFINE FIELD OVERWRITE has_uploaded_profile_picture ON user TYPE bool VALUE $value ?? $before ?? false PERMISSIONS FULL;

-- Keep the existing bytes in place; the dedicated profile-picture storage reads their old keys
-- until a user replaces or removes the image.
FOR $user IN (SELECT * FROM user WHERE avatar_blob != NONE OR oauth_avatar_blob != NONE) {
    UPSERT type::record('profile_picture', record::id($user.id)) SET
        owner = $user.id,
        uploaded_file_key = IF $user.avatar_blob = NONE THEN NONE ELSE type::string(record::id($user.avatar_blob)) END,
        uploaded_content_type = IF $user.avatar_blob = NONE THEN NONE ELSE $user.avatar_blob.file_type END,
        uploaded_width = IF $user.avatar_blob = NONE THEN NONE ELSE $user.avatar_blob.width END,
        uploaded_height = IF $user.avatar_blob = NONE THEN NONE ELSE $user.avatar_blob.height END,
        uploaded_is_legacy = $user.avatar_blob != NONE,
        oauth_file_key = IF $user.oauth_avatar_blob = NONE THEN NONE ELSE type::string(record::id($user.oauth_avatar_blob)) END,
        oauth_content_type = IF $user.oauth_avatar_blob = NONE THEN NONE ELSE $user.oauth_avatar_blob.file_type END,
        oauth_width = IF $user.oauth_avatar_blob = NONE THEN NONE ELSE $user.oauth_avatar_blob.width END,
        oauth_height = IF $user.oauth_avatar_blob = NONE THEN NONE ELSE $user.oauth_avatar_blob.height END,
        oauth_is_legacy = $user.oauth_avatar_blob != NONE,
        oauth_picture_url = $user.oauth_picture_url;
};

UPDATE user SET
    has_uploaded_profile_picture = avatar_blob != NONE,
    has_profile_picture = avatar_blob != NONE OR oauth_avatar_blob != NONE;

REMOVE EVENT blob_user_avatar_unset ON blob;
REMOVE EVENT blob_user_oauth_avatar_unset ON blob;

DELETE blob
WHERE id IN (SELECT VALUE avatar_blob FROM user WHERE avatar_blob != NONE)
   OR id IN (SELECT VALUE oauth_avatar_blob FROM user WHERE oauth_avatar_blob != NONE);

REMOVE FIELD avatar_blob ON user;
REMOVE FIELD oauth_avatar_blob ON user;
REMOVE FIELD oauth_picture_url ON user;

DEFINE EVENT OVERWRITE user_profile_picture_cascade ON user
    WHEN $event = 'DELETE' THEN (DELETE profile_picture WHERE owner = $before.id);
