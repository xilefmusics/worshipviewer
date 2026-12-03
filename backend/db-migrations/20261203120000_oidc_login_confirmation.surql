-- Browser OIDC sign-in can wait for an explicit confirmation before creating the app session.
-- The confirmation cookie is never stored; rows are keyed by its SHA-256 digest.
DEFINE TABLE OVERWRITE oidc_login_confirmation TYPE NORMAL SCHEMAFULL PERMISSIONS NONE;

DEFINE FIELD OVERWRITE expires_at ON oidc_login_confirmation TYPE datetime PERMISSIONS FULL;
DEFINE FIELD OVERWRITE user_id ON oidc_login_confirmation TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE provider ON oidc_login_confirmation TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE redirect_to ON oidc_login_confirmation TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE browser ON oidc_login_confirmation TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE operating_system ON oidc_login_confirmation TYPE option<string> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE device_type ON oidc_login_confirmation TYPE option<string> PERMISSIONS FULL;

DEFINE INDEX OVERWRITE oidc_login_confirmation_expires_idx ON oidc_login_confirmation FIELDS expires_at CONCURRENTLY;
