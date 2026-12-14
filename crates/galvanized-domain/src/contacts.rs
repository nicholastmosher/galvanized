use std::sync::Arc;

pub struct State {
    contact_repo: Arc<dyn ContactRepo>,
}

pub struct ContactId {}

/// Domain representation of a Contact
pub struct Contact {}

/// Data store for Contacts
pub trait ContactRepo {
    fn connect(&self) -> Contact;
    fn list(&self) -> Vec<Contact>;
    fn get(&self, id: &ContactId) -> Contact;
}

pub struct AutomergeContactRepo {
    //
}

impl ContactRepo for AutomergeContactRepo {
    fn connect(&self) -> Contact {
        todo!()
    }

    fn list(&self) -> Vec<Contact> {
        todo!()
    }

    fn get(&self, id: &ContactId) -> Contact {
        todo!()
    }
}
