use perry_ffi::JsValue;
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct Http2SettingsState {
    pub header_table_size: u32,
    pub enable_push: bool,
    pub initial_window_size: u32,
    pub max_frame_size: u32,
    pub max_concurrent_streams: u32,
    pub max_header_size: u32,
    pub max_header_list_size: u32,
    pub enable_connect_protocol: bool,
    /// The SETTINGS identifiers the caller named, as `1 << id`. Node puts only
    /// those on the wire; the fields above still report every value in force.
    pub given: u16,
    /// `customSettings`, and whether this frame has the value.
    pub custom: BTreeMap<u16, (u32, bool)>,
}

impl Default for Http2SettingsState {
    fn default() -> Self {
        Self {
            header_table_size: 4096,
            enable_push: true,
            initial_window_size: 65_535,
            max_frame_size: 16_384,
            max_concurrent_streams: u32::MAX,
            max_header_size: u32::MAX,
            max_header_list_size: u32::MAX,
            enable_connect_protocol: false,
            given: 0,
            custom: BTreeMap::new(),
        }
    }
}

impl Http2SettingsState {
    pub(crate) fn names(&self, id: u16) -> bool {
        self.given & (1 << id) != 0
    }

    /// The (identifier, value) pairs the caller named, in the order in which Node
    /// writes them.
    pub(crate) fn named(&self) -> Vec<(u16, u32)> {
        [
            (1, self.header_table_size),
            (2, self.enable_push as u32),
            (3, self.max_concurrent_streams),
            (4, self.initial_window_size),
            (5, self.max_frame_size),
            (6, self.max_header_list_size),
            (8, self.enable_connect_protocol as u32),
        ]
        .into_iter()
        .filter(|&(id, _)| self.names(id))
        .chain(
            self.custom
                .iter()
                .filter(|(_, set)| set.1)
                .map(|(&id, set)| (id, set.0)),
        )
        .collect()
    }

    /// The next frame builds on these values and has only what is named from here on.
    pub(crate) fn start_frame(&mut self) {
        self.given = 0;
        for set in self.custom.values_mut() {
            set.1 = false;
        }
    }

    /// Takes the records of a SETTINGS payload.
    pub(crate) fn apply_records(&mut self, payload: &[u8]) {
        for &[a, b, value @ ..] in payload.as_chunks::<6>().0 {
            let id = u16::from_be_bytes([a, b]);
            let value = u32::from_be_bytes(value);
            match id {
                1 => self.header_table_size = value,
                2 => self.enable_push = value != 0,
                3 => self.max_concurrent_streams = value,
                4 => self.initial_window_size = value,
                5 => self.max_frame_size = value,
                6 => {
                    self.max_header_list_size = value;
                    self.max_header_size = value;
                }
                8 => self.enable_connect_protocol = value != 0,
                _ => {
                    self.custom.insert(id, (value, true));
                    continue;
                }
            }
            self.given |= 1 << id;
        }
    }

    /// Takes the settings object of a program. Throws what Node throws for a wrong one.
    pub(crate) fn apply_value(&mut self, value: f64) {
        let packed =
            super::http2_settings::js_node_http2_get_packed_settings(value.to_bits() as i64);
        let packed = JsValue::from_object_ptr(packed);
        let records = perry_ffi::bytes::no_gc(|scope| {
            perry_ffi::value_byte_slice(packed, scope).map(<[u8]>::to_vec)
        });
        self.apply_records(&records.unwrap_or_default());
    }

    /// The same for `createServer({ settings })`, whose options reach Rust as JSON.
    pub(crate) fn apply_json(&mut self, parsed: &serde_json::Value) {
        let Some(obj) = parsed.as_object() else {
            return;
        };
        if let Some(v) = obj.get("headerTableSize").and_then(json_u32) {
            self.header_table_size = v;
            self.given |= 1 << 1;
        }
        if let Some(v) = obj.get("enablePush").and_then(|v| v.as_bool()) {
            self.enable_push = v;
            self.given |= 1 << 2;
        }
        if let Some(v) = obj.get("initialWindowSize").and_then(json_u32) {
            self.initial_window_size = v;
            self.given |= 1 << 4;
        }
        if let Some(v) = obj.get("maxFrameSize").and_then(json_u32) {
            self.max_frame_size = v;
            self.given |= 1 << 5;
        }
        if let Some(v) = obj.get("maxConcurrentStreams").and_then(json_u32) {
            self.max_concurrent_streams = v;
            self.given |= 1 << 3;
        }
        if let Some(v) = obj.get("maxHeaderSize").and_then(json_u32) {
            self.max_header_size = v;
            self.max_header_list_size = v;
            self.given |= 1 << 6;
        } else if let Some(v) = obj.get("maxHeaderListSize").and_then(json_u32) {
            self.max_header_list_size = v;
            self.max_header_size = v;
            self.given |= 1 << 6;
        }
        if let Some(v) = obj.get("enableConnectProtocol").and_then(|v| v.as_bool()) {
            self.enable_connect_protocol = v;
            self.given |= 1 << 8;
        }
    }

    pub(crate) fn to_json(&self) -> String {
        let custom: Vec<String> = self
            .custom
            .iter()
            .map(|(id, (value, _))| format!("\"{id}\":{value}"))
            .collect();
        let custom = match custom.is_empty() {
            true => String::new(),
            false => format!(",\"customSettings\":{{{}}}", custom.join(",")),
        };
        format!(
            concat!(
                "{{",
                "\"headerTableSize\":{},",
                "\"enablePush\":{},",
                "\"initialWindowSize\":{},",
                "\"maxFrameSize\":{},",
                "\"maxConcurrentStreams\":{},",
                "\"maxHeaderListSize\":{},",
                "\"maxHeaderSize\":{},",
                "\"enableConnectProtocol\":{}{}",
                "}}"
            ),
            self.header_table_size,
            self.enable_push,
            self.initial_window_size,
            self.max_frame_size,
            self.max_concurrent_streams,
            self.max_header_list_size,
            self.max_header_size,
            self.enable_connect_protocol,
            custom
        )
    }
}

fn json_u32(value: &serde_json::Value) -> Option<u32> {
    let n = value.as_u64()?;
    u32::try_from(n).ok()
}
