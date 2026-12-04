Tests: the delete step's old-receiver test reads its moved heap string through the string accessor, so the test also runs in a build with debug assertions.
