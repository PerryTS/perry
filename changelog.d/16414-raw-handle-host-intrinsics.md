The native-host intrinsics re-read rooted handles after allocating calls, so a moving collection during namespace or descriptor setup no longer leaves a stale pointer.
