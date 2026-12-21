use crate::Store;

pub fn fetch() -> Store {
    crate::util::clean();
    Store::open()
}
