# Business logic constraints for profile pictures

## Static

- Profile-picture metadata is stored in the dedicated **`profile_picture`** table, keyed by its owning **user**. Profile pictures are not blob resources and do not expose blob identifiers.
- Picture bytes are stored by the profile-picture storage service independently from blob metadata and endpoints. On startup, legacy picture files are copied to the dedicated profile-picture directory and their metadata is updated. Failed copies are retried on the next startup; original files remain in blob storage.
- The **`user`** response exposes **`has_profile_picture`** and **`has_uploaded_profile_picture`** flags so clients can avoid requesting absent pictures.

## Endpoints

- **`GET /api/v1/profile-pictures/{user_id}`** requires an authenticated user and returns the uploaded picture, or the cached OAuth picture if there is no upload. All authenticated users may fetch any user’s profile picture. Missing users or pictures return **404**.
- **`PUT /api/v1/profile-pictures/me`** requires authentication and accepts raw JPEG or PNG bytes. The `Content-Type` must match the image bytes; size and dimensions are bounded by server configuration. It replaces the user-uploaded picture and takes precedence over the cached OAuth picture.
- **`DELETE /api/v1/profile-pictures/me`** removes the user-uploaded picture. If an OAuth picture is cached, it becomes the picture returned by **GET**.
- Deleting a user removes their profile-picture metadata and stored picture files.
