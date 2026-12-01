pub use shared::user::{CreateUser, Role, User};

mod model;
pub use model::UserRecord;
pub(crate) use model::user_resource;

pub mod repository;
pub use repository::UserRepository;

mod surreal_repo;
pub use surreal_repo::SurrealUserRepo;

pub mod service;
pub use service::{UserService, UserServiceHandle};

pub mod rest;

pub mod session;
