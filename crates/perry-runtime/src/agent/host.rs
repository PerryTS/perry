/// Claim the worker identity before attaching its heap. The embedder runs the
/// program's shape seed after the heap is ready and before entering JS.
pub fn claim_worker_agent() -> super::AgentId {
    super::claim_identity()
}
