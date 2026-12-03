-- Browser-authorized Worship Viewer CLI sessions use short-lived, single-use
-- requests and codes. Authorization codes are stored by SHA-256 digest only.
DEFINE TABLE OVERWRITE cli_auth_request TYPE NORMAL SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD OVERWRITE redirect_uri ON cli_auth_request TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE state ON cli_auth_request TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE code_challenge ON cli_auth_request TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE expires_at ON cli_auth_request TYPE datetime PERMISSIONS FULL;
DEFINE INDEX OVERWRITE cli_auth_request_expiry ON cli_auth_request FIELDS expires_at CONCURRENTLY;

DEFINE TABLE OVERWRITE cli_auth_code TYPE NORMAL SCHEMAFULL PERMISSIONS NONE;
DEFINE FIELD OVERWRITE user_id ON cli_auth_code TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE redirect_uri ON cli_auth_code TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE state ON cli_auth_code TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE code_challenge ON cli_auth_code TYPE string PERMISSIONS FULL;
DEFINE FIELD OVERWRITE expires_at ON cli_auth_code TYPE datetime PERMISSIONS FULL;
DEFINE INDEX OVERWRITE cli_auth_code_expiry ON cli_auth_code FIELDS expires_at CONCURRENTLY;
