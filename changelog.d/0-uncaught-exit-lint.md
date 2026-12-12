The uncaught-exception exit flushes stdout and stderr through the runtime's
`agent_state::stdio` streams, as the agent-process-state check requires; its
test is formatted with rustfmt. No change in behavior outside an agent.
