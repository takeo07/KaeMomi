use std::collections::HashMap;

use crate::{Entry, EntryKind, Error, Result};

/// 格納パスの長さの上限（O-08）
const MAX_PATH_LEN: usize = 4160;

pub type NodeId = usize;

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// 書庫に項目がなく、配下のパスから補ったフォルダでは `None`
    pub entry: Option<usize>,
    pub is_dir: bool,
    /// フォルダでは配下の合計
    pub size: u64,
    pub packed_size: Option<u64>,
}

/// 平らに並んだ項目から組み立てたフォルダ構造。親の番号は必ず子より小さい。
#[derive(Debug, Clone)]
pub struct ArchiveTree {
    nodes: Vec<Node>,
}

impl ArchiveTree {
    pub const ROOT: NodeId = 0;

    pub fn build(entries: &[Entry]) -> Result<Self> {
        let mut nodes = vec![Node::directory(String::new(), None)];
        let mut dirs: HashMap<(NodeId, &str), NodeId> = HashMap::new();

        for (index, entry) in entries.iter().enumerate() {
            if entry.path.len() > MAX_PATH_LEN {
                return Err(Error::PathTooLong);
            }
            let mut parts = entry
                .path
                .split('/')
                .filter(|part| !part.is_empty() && *part != ".")
                .peekable();
            let mut parent = Self::ROOT;
            while let Some(part) = parts.next() {
                let is_last = parts.peek().is_none();
                if is_last && entry.kind != EntryKind::Directory {
                    let id = nodes.len();
                    nodes.push(Node {
                        name: part.to_owned(),
                        parent: Some(parent),
                        children: Vec::new(),
                        entry: Some(index),
                        is_dir: false,
                        size: entry.size,
                        packed_size: entry.packed_size,
                    });
                    nodes[parent].children.push(id);
                    break;
                }
                let id = *dirs.entry((parent, part)).or_insert_with(|| {
                    let id = nodes.len();
                    nodes.push(Node::directory(part.to_owned(), Some(parent)));
                    nodes[parent].children.push(id);
                    id
                });
                if is_last {
                    nodes[id].entry = Some(index);
                }
                parent = id;
            }
        }

        for id in (1..nodes.len()).rev() {
            let (size, packed) = (nodes[id].size, nodes[id].packed_size);
            if let Some(parent) = nodes[id].parent {
                let parent = &mut nodes[parent];
                parent.size = parent.size.saturating_add(size);
                if let Some(packed) = packed {
                    parent.packed_size =
                        Some(parent.packed_size.unwrap_or(0).saturating_add(packed));
                }
            }
        }
        Ok(Self { nodes })
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    /// ルートを除いた、フォルダとファイルの総数
    pub fn len(&self) -> usize {
        self.nodes.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// ルートから `id` までのフォルダ名。ルート自身は含まない
    pub fn path(&self, id: NodeId) -> Vec<&str> {
        let mut names = Vec::new();
        let mut current = id;
        while let Some(parent) = self.nodes[current].parent {
            names.push(self.nodes[current].name.as_str());
            current = parent;
        }
        names.reverse();
        names
    }

    /// [`Self::path`] の逆。途中までしか一致しなければ、一致した最も深いフォルダを返す
    pub fn find_dir<S: AsRef<str>>(&self, path: &[S]) -> NodeId {
        let mut current = Self::ROOT;
        for name in path {
            let next = self.nodes[current].children.iter().copied().find(|&id| {
                let node = &self.nodes[id];
                node.is_dir && node.name == name.as_ref()
            });
            match next {
                Some(id) => current = id,
                None => break,
            }
        }
        current
    }
}

impl Node {
    fn directory(name: String, parent: Option<NodeId>) -> Self {
        Self {
            name,
            parent,
            children: Vec::new(),
            entry: None,
            is_dir: true,
            size: 0,
            packed_size: None,
        }
    }
}
