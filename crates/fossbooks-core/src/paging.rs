use serde::{Deserialize, Serialize};

pub const MAX_PAGE_SIZE: usize = 5000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PageRequest {
    pub offset: usize,
    pub limit: usize,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 100,
        }
    }
}

impl PageRequest {
    pub fn clamped(self) -> Self {
        Self {
            offset: self.offset,
            limit: self.limit.clamp(1, MAX_PAGE_SIZE),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageResponse<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
}

impl<T> PageResponse<T> {
    pub fn paginate(mut all: Vec<T>, req: PageRequest) -> Self {
        let req = req.clamped();
        let total = all.len();
        let start = req.offset.min(total);
        let end = (start + req.limit).min(total);
        let items = all.drain(start..end).collect();
        Self {
            items,
            total,
            offset: start,
            limit: req.limit,
        }
    }
}
