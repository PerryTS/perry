In a build with facts, a function or other value kept in a private field is now
tracked when the analysis does not know which object a call or a store is on.
Before, a program could give a wrong value there.
