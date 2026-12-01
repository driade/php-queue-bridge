use speedyspec_php_serialize::{PhpKey, PhpValue};

type Properties = Vec<(PhpKey, PhpValue)>;

/// PHP numbers values in traversal order. Keys and R references consume no
/// slot, while r (object identity) consumes a slot of its own.
pub(crate) struct References<'a> {
    slots: Vec<&'a PhpValue>,
    remaining: usize,
}

impl<'a> References<'a> {
    pub(crate) fn new(root: &'a PhpValue) -> Result<Self, String> {
        let mut slots = Vec::new();
        let mut pending = vec![root];
        while let Some(value) = pending.pop() {
            if let PhpValue::Ref(id) | PhpValue::ObjectRef(id) = value {
                if *id == 0 || *id as usize > slots.len() {
                    return Err(format!("invalid PHP reference {id}"));
                }
            }
            if !matches!(value, PhpValue::Ref(_)) {
                slots.push(value);
            }
            if let PhpValue::Array(items)
            | PhpValue::Object {
                properties: items, ..
            } = value
            {
                pending.extend(items.iter().rev().map(|(_, value)| value));
            }
        }
        Ok(Self {
            slots,
            // A small PHP graph can expand into a much larger JSON tree.
            remaining: 16 * 1024 * 1024,
        })
    }

    pub(crate) fn expand(&mut self, value: &'a PhpValue) -> Result<PhpValue, String> {
        self.copy(value, &mut Vec::new())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or("PHP reference expansion exceeds its size limit")?;
        Ok(())
    }

    fn copy(
        &mut self,
        value: &'a PhpValue,
        ancestors: &mut Vec<*const PhpValue>,
    ) -> Result<PhpValue, String> {
        if ancestors.len() == 128 {
            return Err("PHP value exceeds the supported nesting limit".into());
        }
        let address = std::ptr::from_ref(value);
        if ancestors.contains(&address) {
            return Err("cyclic PHP reference cannot be converted to a Rust value".into());
        }
        self.charge(std::mem::size_of::<PhpValue>())?;
        ancestors.push(address);
        let copied = match value {
            PhpValue::Ref(id) | PhpValue::ObjectRef(id) => {
                let target = self.slots[*id as usize - 1];
                if matches!(value, PhpValue::ObjectRef(_))
                    && !matches!(
                        target,
                        PhpValue::Object { .. }
                            | PhpValue::ObjectRef(_)
                            | PhpValue::Enum { .. }
                            | PhpValue::Custom { .. }
                    )
                {
                    return Err(format!("PHP object reference {id} does not name an object"));
                }
                self.copy(target, ancestors)?
            }
            PhpValue::Array(items) => PhpValue::Array(self.copy_items(items, ancestors)?),
            PhpValue::Object { class, properties } => {
                self.charge(class.len())?;
                PhpValue::Object {
                    class: class.clone(),
                    properties: self.copy_items(properties, ancestors)?,
                }
            }
            PhpValue::Str(bytes) => {
                self.charge(bytes.len())?;
                value.clone()
            }
            PhpValue::Custom { class, data } => {
                self.charge(class.len() + data.len())?;
                value.clone()
            }
            PhpValue::Enum { class, case } => {
                self.charge(class.len() + case.len())?;
                value.clone()
            }
            _ => value.clone(),
        };
        ancestors.pop();
        Ok(copied)
    }

    fn copy_items(
        &mut self,
        items: &'a [(PhpKey, PhpValue)],
        ancestors: &mut Vec<*const PhpValue>,
    ) -> Result<Properties, String> {
        items
            .iter()
            .map(|(key, value)| {
                let bytes = match key {
                    PhpKey::Int(_) => 0,
                    PhpKey::Str(bytes) => bytes.len(),
                };
                self.charge(std::mem::size_of::<PhpKey>() + bytes)?;
                Ok((key.clone(), self.copy(value, ancestors)?))
            })
            .collect()
    }
}
