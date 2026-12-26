pub mod drums;
pub mod node;
pub mod reach;
pub mod voice;

use node::{port, NodeKind, NodeSpec, MAX_NODE_INPUTS};
use crate::BLOCK_SIZE;

/// Maximum nodes in a single instrument graph.
pub const MAX_GRAPH_NODES: usize = 32;
// `GraphError::Cycle` keeps one bit per node.
const _: () = assert!(MAX_GRAPH_NODES <= 32);

/// Why an instrument graph cannot be built. The compiler turns each into an
/// error at the line that caused it; the panicking builder methods are for
/// graphs written in code, where any of these is a bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphError {
    /// More than `MAX_GRAPH_NODES` nodes.
    TooManyNodes,
    /// More than `MAX_NODE_INPUTS` connections into this node.
    TooManyInputs { node: u8 },
    /// Some nodes feed themselves through the others. Bit `i` is set for
    /// each node that could not be ordered: the loop and whatever it feeds.
    Cycle { stuck: u32 },
    /// No `out` node.
    NoOutput,
}

/// An edge: the source node, and the [`port`] it lands on at the other end.
#[derive(Clone, Copy)]
pub struct Edge {
    pub src_node: u8,
    pub port: u8,
}

impl Edge {
    pub const NONE: Self = Edge { src_node: 255, port: port::AUDIO };

    #[inline]
    pub fn is_connected(&self) -> bool {
        self.src_node != 255
    }
}

/// Graph topology + node creation specs. Shared across all voices.
/// No runtime DSP state — just the blueprint.
#[derive(Clone)]
pub struct GraphTemplate {
    pub specs: [NodeSpec; MAX_GRAPH_NODES],
    pub node_count: u8,
    pub edges: [[Edge; MAX_NODE_INPUTS]; MAX_GRAPH_NODES],
    pub input_counts: [u8; MAX_GRAPH_NODES],
    pub execution_order: [u8; MAX_GRAPH_NODES],
    pub exec_len: u8,
    pub output_node: u8,
    pub osc_nodes: [u8; MAX_GRAPH_NODES],
    pub osc_pitch_offsets: [f32; MAX_GRAPH_NODES], // semitones offset per osc
    pub osc_count: u8,
    pub env_nodes: [u8; MAX_GRAPH_NODES],
    pub env_count: u8,
    /// One bit per node, set on the envelopes a voice waits for before it
    /// ends: all of them, except those that only move a port (a filter's
    /// sweep with a five-second release shapes nothing once the envelope the
    /// sound goes through has closed). With no other envelope, those too.
    pub hold_mask: u32,
    pub filter_nodes: [u8; MAX_GRAPH_NODES],
    pub filter_count: u8,
    pub output_gain: f32,
    /// Per node, one bit per [`port`] something is wired into; 0 for a node
    /// that only takes audio, which is then processed exactly as before ports.
    pub mod_masks: [u16; MAX_GRAPH_NODES],
    /// One bit per node that has to be told each note's number, moment and
    /// velocity: `rand`, `wander`, `dust`, `tape`, `vel`, an `lfo` with
    /// `bars=`. 0 for a graph without them.
    pub random_mask: u32,
    /// One bit per `key` node: told the pitch whenever the voice is tuned.
    pub key_mask: u32,
    /// One bit per node whose sweep is written in bars and has to be told
    /// the tempo: a `phaser`, `vowel` or `autopan` with `bars=`. 0 for a
    /// graph without them.
    pub tempo_mask: u32,
    /// Samples a note written `~note` takes to slide to its pitch without
    /// starting again; 0, the instrument does not slide and the note starts
    /// anew. From an oscillator's `glide=`.
    pub glide_samples: u32,
    /// `analog`, 0 to 1: how far the voices differ from each other and move
    /// over time ([`crate::analog`]). 0, not at all, and none of it runs.
    pub analog: f32,
    /// What the instrument's variations are drawn from: its name, so two
    /// instruments written alike are not out of tune the same way.
    pub seed: u32,
    /// Per node, what `analog` draws that node's own differences from, with
    /// `seed`. A compiled instrument gives each node a number that is its
    /// name's, so a node added before it does not change it; a graph built
    /// by hand has the node's index.
    pub keys: [u32; MAX_GRAPH_NODES],
    /// One bit per filter node: what `analog` moves the cutoff of.
    pub filter_mask: u32,
    /// One bit per oscillator that is a pulse: its width wanders.
    pub pulse_mask: u32,
    /// One bit per oscillator `analog` leaves in step with the others: one
    /// that modulates another's frequency or syncs it, or is so modulated,
    /// where a ratio a few cents off or a phase left to chance is a different
    /// timbre and not a detune; and one with a pitch envelope, whose attack
    /// is its start. These keep their phase and take only the tuning of the
    /// whole voice. With or without `analog` they share one drift, so the
    /// voice drifts and the ratio holds.
    pub locked_mask: u32,
    /// `spread`, 0 to 1: how far across the field the notes held together
    /// are put ([`crate::stereo`]). 0, every voice in the middle.
    pub spread: f32,
    /// Where each node's output is put, -1 left to 1 right: `pan=` on a
    /// source. 0, where it is.
    pub pans: [f32; MAX_GRAPH_NODES],
    /// One bit per node that runs both its channels: one that makes stereo
    /// by itself, or that something stereo flows into. 0 unless the
    /// instrument is stereo.
    pub stereo_mask: u32,
    /// The instrument puts out two channels: it has a `spread`, a `pan`
    /// node or a `pan=`. One that does not is the mono instrument it always
    /// was, whatever nodes it holds.
    pub stereo: bool,
}

impl GraphTemplate {
    /// Gather what flows into `node` at sample `s`: its audio inputs in the
    /// order they were wired, which is what the node reads, and the sum
    /// arriving at each modulation port. Returns how many audio inputs.
    #[inline]
    pub fn gather(
        &self,
        node: usize,
        bufs: &[[f32; BLOCK_SIZE]; MAX_GRAPH_NODES],
        s: usize,
        audio: &mut [f32; MAX_NODE_INPUTS],
        mods: &mut [f32; port::COUNT],
    ) -> u8 {
        let mut n = 0usize;
        for edge in self.edges[node][..self.input_counts[node] as usize].iter() {
            if !edge.is_connected() {
                continue;
            }
            let v = bufs[edge.src_node as usize][s];
            if edge.port == port::AUDIO {
                audio[n] = v;
                n += 1;
            } else {
                mods[edge.port as usize] += v;
            }
        }
        n as u8
    }

    /// Run every node once, for sample `s`, writing each one's output into
    /// `bufs`.
    #[inline]
    pub fn run_frame<N: AsMut<NodeKind>>(
        &self,
        bufs: &mut [[f32; BLOCK_SIZE]; MAX_GRAPH_NODES],
        s: usize,
        nodes: &mut [Option<N>; MAX_GRAPH_NODES],
    ) {
        for &idx in &self.execution_order[..self.exec_len as usize] {
            let node_idx = idx as usize;
            let mut audio = [0.0f32; MAX_NODE_INPUTS];
            let mut mods = [0.0f32; port::COUNT];
            let n = self.gather(node_idx, bufs, s, &mut audio, &mut mods);
            if let Some(node) = nodes[node_idx].as_mut() {
                let node = node.as_mut();
                let mask = self.mod_masks[node_idx];
                if mask != 0 {
                    node.modulate(&mods, mask);
                }
                if n > 1 {
                    node.add_up(&mut audio, n);
                }
                bufs[node_idx][s] = node.process(&audio, n);
            }
        }
    }

    /// Make the instrument stereo if `spread` or any of `pans` says so, or
    /// it holds a `pan` node, and find which of its nodes then run both
    /// channels. Otherwise nothing changes.
    ///
    /// `spread` by itself makes no node run both channels: it places the
    /// voices and nothing else, so each voice is the samples it was and the
    /// mono sum is the instrument without it whatever the instrument holds.
    /// Only a `pan` node or a `pan=` puts the nodes after it, and the
    /// effects that are stereo by nature, on two channels. (It used to be
    /// any `spread` over 0: `spread 1%` on an instrument with a `chorus`
    /// inside was another chorus, its mono sum 1.4 dB down.)
    pub fn set_stereo(&mut self, spread: f32, pans: [f32; MAX_GRAPH_NODES]) {
        let n = self.node_count as usize;
        let has_pan = self.specs[..n].iter().any(|s| matches!(s, NodeSpec::Pan { .. }));
        let placed = has_pan || pans[..n].iter().any(|p| *p != 0.0);
        self.spread = spread;
        self.pans = pans;
        self.stereo = spread > 0.0 || placed;
        self.stereo_mask = 0;
        if !placed {
            return;
        }
        // In the order they run, so a node's inputs are settled before it.
        let mut wide = 0u32;
        for &idx in &self.execution_order[..self.exec_len as usize] {
            let i = idx as usize;
            let fed = self.edges[i][..self.input_counts[i] as usize]
                .iter()
                .any(|e| e.is_connected() && e.port == port::AUDIO && wide & (1 << e.src_node) != 0);
            if fed || self.specs[i].makes_stereo() {
                self.stereo_mask |= 1 << i;
            }
            if self.stereo_mask & (1 << i) != 0 || pans[i] != 0.0 {
                wide |= 1 << i;
            }
        }
    }

    /// Whether any node of a stereo instrument has two channels: with none,
    /// every voice is mono up to where it is placed, and runs as one.
    #[inline]
    pub fn runs_stereo(&self) -> bool {
        self.stereo && (self.stereo_mask != 0 || self.pans[..self.node_count as usize].iter().any(|p| *p != 0.0))
    }

    /// [`Self::run_frame`] for an instrument some of whose nodes are stereo:
    /// every node writes a left and a right sample. A node that is not
    /// stereo runs once, as it always does, and writes the same to both; a
    /// `pan=` then puts it where it goes.
    ///
    /// Kept out of line: inlined next to [`Self::run_frame`] in the voice
    /// loop it cost every mono instrument 4 ns a voice a sample.
    #[inline(never)]
    pub fn run_frame_stereo<N: AsMut<NodeKind>>(
        &self,
        left: &mut [[f32; BLOCK_SIZE]; MAX_GRAPH_NODES],
        right: &mut [[f32; BLOCK_SIZE]; MAX_GRAPH_NODES],
        s: usize,
        nodes: &mut [Option<N>; MAX_GRAPH_NODES],
    ) {
        for &idx in &self.execution_order[..self.exec_len as usize] {
            let node_idx = idx as usize;
            let mut audio = [0.0f32; MAX_NODE_INPUTS];
            let mut mods = [0.0f32; port::COUNT];
            // The ports read the middle of what is wired into them: a source
            // with a `pan=` modulates as much wherever it sits. (Half the sum
            // of two equal samples is that sample, to the bit.)
            let n = self.gather(node_idx, left, s, &mut audio, &mut mods);
            if self.mod_masks[node_idx] != 0 {
                mods = [0.0f32; port::COUNT];
                for edge in self.edges[node_idx][..self.input_counts[node_idx] as usize].iter() {
                    if edge.is_connected() && edge.port != port::AUDIO {
                        let src = edge.src_node as usize;
                        mods[edge.port as usize] += 0.5 * (left[src][s] + right[src][s]);
                    }
                }
            }
            let Some(node) = nodes[node_idx].as_mut() else { continue };
            let node = node.as_mut();
            let mask = self.mod_masks[node_idx];
            if mask != 0 {
                node.modulate(&mods, mask);
            }
            let (mut l, mut r);
            if self.stereo_mask & (1 << node_idx) != 0 {
                let mut audio_r = [0.0f32; MAX_NODE_INPUTS];
                let mut k = 0usize;
                for edge in self.edges[node_idx][..self.input_counts[node_idx] as usize].iter() {
                    if edge.is_connected() && edge.port == port::AUDIO {
                        audio_r[k] = right[edge.src_node as usize][s];
                        k += 1;
                    }
                }
                if n > 1 {
                    node.add_up(&mut audio, n);
                    node.add_up(&mut audio_r, n);
                }
                (l, r) = node.process_pair(&audio, &audio_r, n);
            } else {
                if n > 1 {
                    node.add_up(&mut audio, n);
                }
                l = node.process(&audio, n);
                r = l;
            }
            let pos = self.pans[node_idx];
            if pos != 0.0 {
                (l, r) = crate::stereo::place(l, r, pos);
            }
            left[node_idx][s] = l;
            right[node_idx][s] = r;
        }
    }

    /// Instantiate fresh runtime nodes for a voice.
    pub fn create_nodes(&self) -> [Option<NodeKind>; MAX_GRAPH_NODES] {
        let mut nodes: [Option<NodeKind>; MAX_GRAPH_NODES] = core::array::from_fn(|_| None);
        let n = self.node_count as usize;
        for (node, spec) in nodes[..n].iter_mut().zip(self.specs[..n].iter()) {
            *node = Some(spec.instantiate());
        }
        nodes
    }
}

/// Runtime graph: per-voice node state.
pub struct Graph {
    pub nodes: [Option<NodeKind>; MAX_GRAPH_NODES],
    pub buffers: [[f32; BLOCK_SIZE]; MAX_GRAPH_NODES],
}

impl Default for Graph {
    fn default() -> Self {
        Self::new()
    }
}

impl Graph {
    pub fn new() -> Self {
        Self { nodes: core::array::from_fn(|_| None), buffers: [[0.0; BLOCK_SIZE]; MAX_GRAPH_NODES] }
    }

    /// Create from a template with fresh node instances.
    pub fn from_template(template: &GraphTemplate) -> Self {
        Self { nodes: template.create_nodes(), buffers: [[0.0; BLOCK_SIZE]; MAX_GRAPH_NODES] }
    }

    /// Re-initialize nodes from template (for voice reuse).
    pub fn reinit(&mut self, template: &GraphTemplate) {
        self.nodes = template.create_nodes();
    }

    /// Process one block. Writes output to `output`.
    pub fn process_block(&mut self, template: &GraphTemplate, output: &mut [f32]) {
        let len = output.len().min(BLOCK_SIZE);

        for s in 0..len {
            template.run_frame(&mut self.buffers, s, &mut self.nodes);
        }

        // Copy output
        let out_idx = template.output_node as usize;
        output[..len].copy_from_slice(&self.buffers[out_idx][..len]);
    }

    pub fn gate_on(&mut self, template: &GraphTemplate) {
        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_on();
            }
        }
        for &n in &template.filter_nodes[..template.filter_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_on();
            }
        }
    }

    pub fn gate_off(&mut self, template: &GraphTemplate) {
        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_off();
            }
        }
        for &n in &template.filter_nodes[..template.filter_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_off();
            }
        }
    }

    pub fn set_frequency(&mut self, template: &GraphTemplate, freq: f32) {
        for i in 0..template.osc_count as usize {
            let idx = template.osc_nodes[i] as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                let offset = template.osc_pitch_offsets[i];
                let f = if offset != 0.0 { freq * crate::math::pow2(offset / 12.0) } else { freq };
                node.set_frequency(f);
            }
        }
    }

    pub fn all_envelopes_idle(&self, template: &GraphTemplate) -> bool {
        if template.env_count == 0 {
            return true;
        }
        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if template.hold_mask & (1 << n) == 0 {
                continue;
            }
            if let Some(ref node) = self.nodes[idx] {
                if !node.is_idle() {
                    return false;
                }
            }
        }
        true
    }

    pub fn reset(&mut self) {
        for n in self.nodes.iter_mut().flatten() {
            n.reset();
        }
    }
}

// ── Graph Builder ──

pub struct GraphBuilder {
    specs: [NodeSpec; MAX_GRAPH_NODES],
    edges: [[Edge; MAX_NODE_INPUTS]; MAX_GRAPH_NODES],
    input_counts: [u8; MAX_GRAPH_NODES],
    node_count: u8,
    output_node: Option<u8>,
    control_envs: u32,
}

impl Default for GraphBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphBuilder {
    pub fn new() -> Self {
        Self {
            specs: [NodeSpec::Output; MAX_GRAPH_NODES], // dummy default
            edges: [[Edge::NONE; MAX_NODE_INPUTS]; MAX_GRAPH_NODES],
            input_counts: [0; MAX_GRAPH_NODES],
            node_count: 0,
            output_node: None,
            control_envs: 0,
        }
    }

    /// How many nodes there are: the index the next one gets.
    pub fn node_count(&self) -> usize {
        self.node_count as usize
    }

    /// Add a node, returns its index.
    pub fn add_node(&mut self, spec: NodeSpec) -> u8 {
        self.try_add_node(spec).expect("graph full")
    }

    /// Add a node, or say the graph is full.
    pub fn try_add_node(&mut self, spec: NodeSpec) -> Result<u8, GraphError> {
        let idx = self.node_count;
        if idx as usize >= MAX_GRAPH_NODES {
            return Err(GraphError::TooManyNodes);
        }
        if matches!(spec, NodeSpec::Output) {
            self.output_node = Some(idx);
        }
        self.specs[idx as usize] = spec;
        self.node_count += 1;
        Ok(idx)
    }

    /// Connect src output -> dst's next available input.
    pub fn connect(&mut self, src: u8, dst: u8) {
        self.try_connect(src, dst).expect("too many inputs on a node")
    }

    /// Connect, or say `dst` has no input left.
    pub fn try_connect(&mut self, src: u8, dst: u8) -> Result<(), GraphError> {
        self.try_connect_port(src, dst, port::AUDIO)
    }

    /// Connect `src` into one of `dst`'s [`port`]s.
    pub fn try_connect_port(&mut self, src: u8, dst: u8, port: u8) -> Result<(), GraphError> {
        let d = dst as usize;
        let inp = self.input_counts[d] as usize;
        if inp >= MAX_NODE_INPUTS {
            return Err(GraphError::TooManyInputs { node: dst });
        }
        self.edges[d][inp] = Edge { src_node: src, port };
        self.input_counts[d] += 1;
        Ok(())
    }

    /// Say that the envelope `idx` only moves ports: no sound goes through
    /// it, so a voice does not wait for it to end (see `hold_mask`).
    pub fn mark_control(&mut self, idx: u8) {
        self.control_envs |= 1 << idx;
    }

    /// Build the GraphTemplate with topological sort.
    pub fn build(self) -> GraphTemplate {
        match self.try_build() {
            Ok(t) => t,
            Err(e) => panic!("cannot build graph: {:?}", e),
        }
    }

    /// Build, or say why the graph cannot run: no output, or a loop.
    pub fn try_build(self) -> Result<GraphTemplate, GraphError> {
        let output_node = self.output_node.ok_or(GraphError::NoOutput)?;
        let node_count = self.node_count;

        // Identify osc/env/filter nodes
        let mut osc_nodes = [0u8; MAX_GRAPH_NODES];
        let mut osc_pitch_offsets = [0.0f32; MAX_GRAPH_NODES];
        let mut osc_count = 0u8;
        let mut env_nodes = [0u8; MAX_GRAPH_NODES];
        let mut env_count = 0u8;
        let mut filter_nodes = [0u8; MAX_GRAPH_NODES];
        let mut filter_count = 0u8;

        for (i, spec) in self.specs[..node_count as usize].iter().enumerate() {
            if spec.is_oscillator() {
                let offset = if let NodeSpec::Osc { pitch_semitones, .. } = *spec { pitch_semitones } else { 0.0 };
                osc_nodes[osc_count as usize] = i as u8;
                osc_pitch_offsets[osc_count as usize] = offset;
                osc_count += 1;
            }
            if spec.is_envelope() {
                env_nodes[env_count as usize] = i as u8;
                env_count += 1;
            }
            if spec.has_filter_env() {
                filter_nodes[filter_count as usize] = i as u8;
                filter_count += 1;
            }
        }

        // Topological sort (Kahn's algorithm)
        let mut in_degree = [0u16; MAX_GRAPH_NODES];
        for (dst, degree) in in_degree[..node_count as usize].iter_mut().enumerate() {
            for edge in &self.edges[dst][..self.input_counts[dst] as usize] {
                if edge.is_connected() {
                    *degree += 1;
                }
            }
        }

        // Adjacency: src -> [dependents]
        let mut dep_list: [[u8; MAX_GRAPH_NODES]; MAX_GRAPH_NODES] = [[0; MAX_GRAPH_NODES]; MAX_GRAPH_NODES];
        let mut dep_counts = [0u8; MAX_GRAPH_NODES];

        for dst in 0..node_count as usize {
            for edge in &self.edges[dst][..self.input_counts[dst] as usize] {
                if edge.is_connected() {
                    let src = edge.src_node as usize;
                    let dc = dep_counts[src] as usize;
                    dep_list[src][dc] = dst as u8;
                    dep_counts[src] += 1;
                }
            }
        }

        let mut queue = [0u8; MAX_GRAPH_NODES];
        let mut q_head = 0usize;
        let mut q_tail = 0usize;

        for (i, &degree) in in_degree[..node_count as usize].iter().enumerate() {
            if degree == 0 {
                queue[q_tail] = i as u8;
                q_tail += 1;
            }
        }

        let mut execution_order = [0u8; MAX_GRAPH_NODES];
        let mut exec_len = 0u8;

        while q_head < q_tail {
            let node = queue[q_head];
            q_head += 1;
            execution_order[exec_len as usize] = node;
            exec_len += 1;

            for &d in dep_list[node as usize][..dep_counts[node as usize] as usize].iter() {
                let dep = d as usize;
                in_degree[dep] -= 1;
                if in_degree[dep] == 0 {
                    queue[q_tail] = dep as u8;
                    q_tail += 1;
                }
            }
        }

        if exec_len != node_count {
            // One bit per node; there is at least the output, and at most 32.
            let mut stuck = u32::MAX >> (32 - node_count as u32);
            for &n in &execution_order[..exec_len as usize] {
                stuck &= !(1 << n);
            }
            return Err(GraphError::Cycle { stuck });
        }

        let envs = env_nodes[..env_count as usize].iter().fold(0u32, |m, &n| m | 1 << n);
        let hold_mask = if envs & !self.control_envs != 0 { envs & !self.control_envs } else { envs };

        let random_mask = self.specs[..node_count as usize].iter().enumerate().fold(0u32, |m, (i, spec)| {
            if spec.is_random() {
                m | 1 << i
            } else {
                m
            }
        });

        let key_mask = self.specs[..node_count as usize].iter().enumerate().fold(0u32, |m, (i, spec)| {
            if matches!(spec, NodeSpec::Key { .. }) {
                m | 1 << i
            } else {
                m
            }
        });

        let tempo_mask = self.specs[..node_count as usize].iter().enumerate().fold(0u32, |m, (i, spec)| {
            if spec.follows_tempo() {
                m | 1 << i
            } else {
                m
            }
        });

        let mut filter_mask = 0u32;
        let mut pulse_mask = 0u32;
        let mut locked_mask = 0u32;
        for (i, spec) in self.specs[..node_count as usize].iter().enumerate() {
            if spec.is_filter() {
                filter_mask |= 1 << i;
            }
            if let NodeSpec::Osc { waveform, pitch_env, .. } = spec {
                if matches!(waveform, crate::primitives::oscillator::Waveform::Pulse(_)) {
                    pulse_mask |= 1 << i;
                }
                if *pitch_env != 0.0 {
                    locked_mask |= 1 << i;
                }
            }
        }
        // Whatever reaches an `fm` or a `sync` port, through however many
        // nodes, and the oscillator it lands on.
        let mut stack = [0u8; MAX_GRAPH_NODES];
        let mut seen = 0u32;
        for dst in 0..node_count as usize {
            for e in &self.edges[dst][..self.input_counts[dst] as usize] {
                if e.is_connected() && (e.port == port::FM || e.port == port::SYNC) {
                    locked_mask |= 1 << dst;
                    let mut top = 0;
                    if seen & (1 << e.src_node) == 0 {
                        seen |= 1 << e.src_node;
                        stack[top] = e.src_node;
                        top += 1;
                    }
                    while top > 0 {
                        top -= 1;
                        let n = stack[top] as usize;
                        for up in &self.edges[n][..self.input_counts[n] as usize] {
                            if up.is_connected() && seen & (1 << up.src_node) == 0 {
                                seen |= 1 << up.src_node;
                                stack[top] = up.src_node;
                                top += 1;
                            }
                        }
                    }
                }
            }
        }
        locked_mask |= seen;

        let mut mod_masks = [0u16; MAX_GRAPH_NODES];
        for (mask, (edges, &count)) in mod_masks.iter_mut().zip(self.edges.iter().zip(self.input_counts.iter())) {
            for e in &edges[..count as usize] {
                if e.port != port::AUDIO {
                    *mask |= port::bit(e.port);
                }
            }
        }

        Ok(GraphTemplate {
            specs: self.specs,
            node_count,
            edges: self.edges,
            input_counts: self.input_counts,
            execution_order,
            exec_len,
            output_node,
            osc_nodes,
            osc_pitch_offsets,
            osc_count,
            env_nodes,
            env_count,
            hold_mask,
            filter_nodes,
            filter_count,
            output_gain: 1.0,
            mod_masks,
            random_mask,
            key_mask,
            tempo_mask,
            glide_samples: 0,
            analog: 0.0,
            seed: 0,
            keys: core::array::from_fn(|i| i as u32),
            filter_mask,
            pulse_mask,
            locked_mask,
            spread: 0.0,
            pans: [0.0; MAX_GRAPH_NODES],
            stereo_mask: 0,
            stereo: false,
        })
    }
}
