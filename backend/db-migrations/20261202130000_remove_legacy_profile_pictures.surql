-- Require the preceding release to copy all legacy files before removing their location flags.
IF array::len((SELECT id FROM profile_picture WHERE uploaded_is_legacy = true OR oauth_is_legacy = true)) > 0 {
    THROW 'Legacy profile pictures remain. Run the profile picture migration release before upgrading.';
};
REMOVE FIELD uploaded_is_legacy ON profile_picture;
REMOVE FIELD oauth_is_legacy ON profile_picture;
UPDATE profile_picture UNSET uploaded_is_legacy, oauth_is_legacy;
