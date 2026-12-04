// Checked miscellaneous records. Keep module paths for section-ordered IDs.
mod record_atoms {
    use super::*;
    mod atoms_0 {
        use super::*;
        runtime_atom!(RECORD_ATOM_0, "sharedKey", "7368617265644b6579");
        runtime_atom!(RECORD_ATOM_1, "ciphertext", "63697068657274657874");
        runtime_atom!(RECORD_ATOM_2, "changes", "6368616e676573");
        runtime_atom!(
            RECORD_ATOM_3,
            "lastInsertRowid",
            "6c617374496e73657274526f776964"
        );
        runtime_atom!(RECORD_ATOM_4, "address", "61646472657373");
        runtime_atom!(RECORD_ATOM_6, "map", "6d6170");
        runtime_atom!(RECORD_ATOM_7, "host", "686f7374");
        runtime_atom!(RECORD_ATOM_8, "port", "706f7274");
        runtime_atom!(RECORD_ATOM_9, "path", "70617468");
        runtime_atom!(RECORD_ATOM_10, "keepAlive", "6b656570416c697665");
        runtime_atom!(
            RECORD_ATOM_11,
            "keepAliveInitialDelay",
            "6b656570416c697665496e697469616c44656c6179"
        );
        runtime_atom!(reuse RECORD_ATOM_12, "name", "6e616d65");
        runtime_atom!(RECORD_ATOM_13, "message", "6d657373616765");
        runtime_atom!(RECORD_ATOM_14, "code", "636f6465");
        runtime_atom!(RECORD_ATOM_15, "errno", "6572726e6f");
        runtime_atom!(RECORD_ATOM_16, "syscall", "73797363616c6c");
        runtime_atom!(RECORD_ATOM_17, "family", "66616d696c79");
        runtime_atom!(RECORD_ATOM_18, "flowlabel", "666c6f776c6162656c");
        runtime_atom!(reuse RECORD_ATOM_21, "type", "74797065");
        runtime_atom!(RECORD_ATOM_22, "format", "666f726d6174");
        runtime_atom!(RECORD_ATOM_23, "width", "7769647468");
        runtime_atom!(RECORD_ATOM_24, "height", "686569676874");
        runtime_atom!(RECORD_ATOM_25, "channels", "6368616e6e656c73");
        runtime_atom!(RECORD_ATOM_26, "size", "73697a65");
        runtime_atom!(RECORD_ATOM_27, "space", "7370616365");
        runtime_atom!(RECORD_ATOM_28, "hasAlpha", "686173416c706861");
        runtime_atom!(reuse RECORD_ATOM_30, "writable", "7772697461626c65");
        runtime_atom!(RECORD_ATOM_31, "enumerable", "656e756d657261626c65");
        runtime_atom!(RECORD_ATOM_32, "configurable", "636f6e666967757261626c65");
        runtime_atom!(RECORD_ATOM_33, "get", "676574");
        runtime_atom!(RECORD_ATOM_34, "set", "736574");
        runtime_atom!(RECORD_ATOM_35, "node", "6e6f6465");
        runtime_atom!(RECORD_ATOM_36, "v8", "7638");
        runtime_atom!(RECORD_ATOM_37, "perry", "7065727279");
        runtime_atom!(RECORD_ATOM_38, "uv", "7576");
        runtime_atom!(RECORD_ATOM_39, "modules", "6d6f64756c6573");
        runtime_atom!(RECORD_ATOM_40, "openssl", "6f70656e73736c");
        runtime_atom!(RECORD_ATOM_41, "zlib", "7a6c6962");
        runtime_atom!(RECORD_ATOM_42, "ares", "61726573");
        runtime_atom!(RECORD_ATOM_43, "icu", "696375");
        runtime_atom!(RECORD_ATOM_44, "unicode", "756e69636f6465");
        runtime_atom!(RECORD_ATOM_45, "napi", "6e617069");
        runtime_atom!(RECORD_ATOM_46, "llhttp", "6c6c68747470");
        runtime_atom!(RECORD_ATOM_47, "nghttp2", "6e676874747032");
        runtime_atom!(RECORD_ATOM_48, "undici", "756e64696369");
        runtime_atom!(RECORD_ATOM_49, "user", "75736572");
        runtime_atom!(RECORD_ATOM_50, "nice", "6e696365");
        runtime_atom!(RECORD_ATOM_51, "sys", "737973");
        runtime_atom!(RECORD_ATOM_52, "idle", "69646c65");
        runtime_atom!(RECORD_ATOM_53, "irq", "697271");
        runtime_atom!(RECORD_ATOM_54, "model", "6d6f64656c");
        runtime_atom!(RECORD_ATOM_55, "speed", "7370656564");
        runtime_atom!(RECORD_ATOM_56, "times", "74696d6573");
        runtime_atom!(RECORD_ATOM_57, "uid", "756964");
        runtime_atom!(RECORD_ATOM_58, "gid", "676964");
        runtime_atom!(RECORD_ATOM_59, "username", "757365726e616d65");
        runtime_atom!(RECORD_ATOM_60, "homedir", "686f6d65646972");
        runtime_atom!(RECORD_ATOM_61, "shell", "7368656c6c");
        runtime_atom!(RECORD_ATOM_62, "root", "726f6f74");
        runtime_atom!(RECORD_ATOM_63, "dir", "646972");
        runtime_atom!(RECORD_ATOM_64, "base", "62617365");
        runtime_atom!(RECORD_ATOM_65, "ext", "657874");
        runtime_atom!(RECORD_ATOM_66, "active", "616374697665");
        runtime_atom!(RECORD_ATOM_67, "utilization", "7574696c697a6174696f6e");
        runtime_atom!(
            RECORD_ATOM_68,
            "eventLoopUtilization",
            "6576656e744c6f6f705574696c697a6174696f6e"
        );
        runtime_atom!(RECORD_ATOM_69, "nodeTiming", "6e6f646554696d696e67");
        runtime_atom!(RECORD_ATOM_70, "timeOrigin", "74696d654f726967696e");
        runtime_atom!(RECORD_ATOM_71, "entryType", "656e74727954797065");
        runtime_atom!(RECORD_ATOM_72, "startTime", "737461727454696d65");
        runtime_atom!(RECORD_ATOM_73, "duration", "6475726174696f6e");
        runtime_atom!(RECORD_ATOM_74, "nodeStart", "6e6f64655374617274");
        runtime_atom!(RECORD_ATOM_75, "v8Start", "76385374617274");
        runtime_atom!(
            RECORD_ATOM_76,
            "bootstrapComplete",
            "626f6f747374726170436f6d706c657465"
        );
        runtime_atom!(RECORD_ATOM_77, "environment", "656e7669726f6e6d656e74");
        runtime_atom!(RECORD_ATOM_78, "loopStart", "6c6f6f705374617274");
        runtime_atom!(RECORD_ATOM_79, "loopExit", "6c6f6f7045786974");
        runtime_atom!(RECORD_ATOM_80, "idleTime", "69646c6554696d65");
        runtime_atom!(RECORD_ATOM_81, "loopCount", "6c6f6f70436f756e74");
        runtime_atom!(RECORD_ATOM_82, "events", "6576656e7473");
        runtime_atom!(
            RECORD_ATOM_83,
            "eventsWaiting",
            "6576656e747357616974696e67"
        );
        runtime_atom!(RECORD_ATOM_84, "x", "78");
        runtime_atom!(RECORD_ATOM_85, "y", "79");
        runtime_atom!(RECORD_ATOM_86, "button", "627574746f6e");
        runtime_atom!(RECORD_ATOM_87, "pointerType", "706f696e74657254797065");
        runtime_atom!(RECORD_ATOM_88, "status", "737461747573");
        runtime_atom!(RECORD_ATOM_89, "reason", "726561736f6e");
        runtime_atom!(RECORD_ATOM_90, "promise", "70726f6d697365");
    }
    pub(super) use atoms_0::*;
    mod atoms_1 {
        use super::*;
        runtime_atom!(RECORD_ATOM_91, "resolve", "7265736f6c7665");
        runtime_atom!(RECORD_ATOM_92, "reject", "72656a656374");
        runtime_atom!(RECORD_ATOM_93, "ctrl", "6374726c");
        runtime_atom!(RECORD_ATOM_94, "shift", "7368696674");
        runtime_atom!(RECORD_ATOM_95, "meta", "6d657461");
        runtime_atom!(RECORD_ATOM_96, "sequence", "73657175656e6365");
        runtime_atom!(RECORD_ATOM_97, "top", "746f70");
        runtime_atom!(RECORD_ATOM_98, "right", "7269676874");
        runtime_atom!(RECORD_ATOM_99, "bottom", "626f74746f6d");
        runtime_atom!(RECORD_ATOM_100, "left", "6c656674");
        runtime_atom!(RECORD_ATOM_101, "cols", "636f6c73");
        runtime_atom!(RECORD_ATOM_102, "rows", "726f7773");
        runtime_atom!(
            RECORD_ATOM_103,
            "__perryImageHandle",
            "5f5f7065727279496d61676548616e646c65"
        );
        runtime_atom!(RECORD_ATOM_104, "ready", "7265616479");
        runtime_atom!(RECORD_ATOM_105, "aspectRatio", "617370656374526174696f");
        runtime_atom!(RECORD_ATOM_106, "displayScale", "646973706c61795363616c65");
        runtime_atom!(
            RECORD_ATOM_107,
            "horizontalSizeClass",
            "686f72697a6f6e74616c53697a65436c617373"
        );
        runtime_atom!(
            RECORD_ATOM_108,
            "verticalSizeClass",
            "766572746963616c53697a65436c617373"
        );
        runtime_atom!(RECORD_ATOM_109, "orientation", "6f7269656e746174696f6e");
        runtime_atom!(RECORD_ATOM_110, "windowMode", "77696e646f774d6f6465");
        runtime_atom!(
            RECORD_ATOM_111,
            "isMultitasking",
            "69734d756c74697461736b696e67"
        );
        runtime_atom!(
            RECORD_ATOM_112,
            "isFourByThree",
            "6973466f757242795468726565"
        );
        runtime_atom!(RECORD_ATOM_113, "systemFrameX", "73797374656d4672616d6558");
        runtime_atom!(RECORD_ATOM_114, "systemFrameY", "73797374656d4672616d6559");
        runtime_atom!(
            RECORD_ATOM_115,
            "systemFrameWidth",
            "73797374656d4672616d655769647468"
        );
        runtime_atom!(
            RECORD_ATOM_116,
            "systemFrameHeight",
            "73797374656d4672616d65486569676874"
        );
        runtime_atom!(
            RECORD_ATOM_117,
            "isInteractivelyResizing",
            "6973496e7465726163746976656c79526573697a696e67"
        );
        runtime_atom!(
            RECORD_ATOM_118,
            "isInterfaceOrientationLocked",
            "6973496e746572666163654f7269656e746174696f6e4c6f636b6564"
        );
        runtime_atom!(RECORD_ATOM_119, "safeAreaTop", "7361666541726561546f70");
        runtime_atom!(
            RECORD_ATOM_120,
            "safeAreaRight",
            "73616665417265615269676874"
        );
        runtime_atom!(
            RECORD_ATOM_121,
            "safeAreaBottom",
            "7361666541726561426f74746f6d"
        );
        runtime_atom!(RECORD_ATOM_122, "safeAreaLeft", "73616665417265614c656674");
        runtime_atom!(RECORD_ATOM_123, "userCPUTime", "7573657243505554696d65");
        runtime_atom!(
            RECORD_ATOM_124,
            "systemCPUTime",
            "73797374656d43505554696d65"
        );
        runtime_atom!(RECORD_ATOM_125, "maxRSS", "6d6178525353");
        runtime_atom!(
            RECORD_ATOM_126,
            "sharedMemorySize",
            "7368617265644d656d6f727953697a65"
        );
        runtime_atom!(
            RECORD_ATOM_127,
            "unsharedDataSize",
            "756e7368617265644461746153697a65"
        );
        runtime_atom!(
            RECORD_ATOM_128,
            "unsharedStackSize",
            "756e736861726564537461636b53697a65"
        );
        runtime_atom!(
            RECORD_ATOM_129,
            "minorPageFault",
            "6d696e6f72506167654661756c74"
        );
        runtime_atom!(
            RECORD_ATOM_130,
            "majorPageFault",
            "6d616a6f72506167654661756c74"
        );
        runtime_atom!(RECORD_ATOM_131, "swappedOut", "737761707065644f7574");
        runtime_atom!(RECORD_ATOM_132, "fsRead", "667352656164");
        runtime_atom!(RECORD_ATOM_133, "fsWrite", "66735772697465");
        runtime_atom!(RECORD_ATOM_134, "ipcSent", "69706353656e74");
        runtime_atom!(RECORD_ATOM_135, "ipcReceived", "6970635265636569766564");
        runtime_atom!(RECORD_ATOM_136, "signalsCount", "7369676e616c73436f756e74");
        runtime_atom!(
            RECORD_ATOM_137,
            "voluntaryContextSwitches",
            "766f6c756e74617279436f6e746578745377697463686573"
        );
        runtime_atom!(
            RECORD_ATOM_138,
            "involuntaryContextSwitches",
            "696e766f6c756e74617279436f6e746578745377697463686573"
        );
        runtime_atom!(RECORD_ATOM_139, "system", "73797374656d");
        runtime_atom!(RECORD_ATOM_140, "rss", "727373");
        runtime_atom!(RECORD_ATOM_141, "heapTotal", "68656170546f74616c");
        runtime_atom!(RECORD_ATOM_142, "heapUsed", "6865617055736564");
        runtime_atom!(RECORD_ATOM_143, "external", "65787465726e616c");
        runtime_atom!(RECORD_ATOM_144, "arrayBuffers", "617272617942756666657273");
        runtime_atom!(RECORD_ATOM_145, "register", "7265676973746572");
        runtime_atom!(
            RECORD_ATOM_146,
            "registerBeforeExit",
            "72656769737465724265666f726545786974"
        );
        runtime_atom!(RECORD_ATOM_147, "unregister", "756e7265676973746572");
        runtime_atom!(RECORD_ATOM_148, "ref", "726566");
        runtime_atom!(RECORD_ATOM_149, "unref", "756e726566");
        runtime_atom!(reuse RECORD_ATOM_150, "constructor", "636f6e7374727563746f72");
        runtime_atom!(RECORD_ATOM_151, "findEntry", "66696e64456e747279");
        runtime_atom!(RECORD_ATOM_152, "findOrigin", "66696e644f726967696e");
        runtime_atom!(RECORD_ATOM_153, "lineLengths", "6c696e654c656e67746873");
        runtime_atom!(RECORD_ATOM_154, "payload", "7061796c6f6164");
        runtime_atom!(RECORD_ATOM_155, "enabled", "656e61626c6564");
        runtime_atom!(RECORD_ATOM_156, "nodeModules", "6e6f64654d6f64756c6573");
        runtime_atom!(
            RECORD_ATOM_157,
            "generatedCode",
            "67656e657261746564436f6465"
        );
        runtime_atom!(RECORD_ATOM_158, "directory", "6469726563746f7279");
        runtime_atom!(RECORD_ATOM_159, "deregister", "64657265676973746572");
        runtime_atom!(RECORD_ATOM_160, "load", "6c6f6164");
        runtime_atom!(RECORD_ATOM_161, "url", "75726c");
        runtime_atom!(RECORD_ATOM_162, "source", "736f75726365");
        runtime_atom!(RECORD_ATOM_163, "parentURL", "706172656e7455524c");
        runtime_atom!(RECORD_ATOM_164, "has", "686173");
        runtime_atom!(RECORD_ATOM_165, "drop", "64726f70");
        runtime_atom!(RECORD_ATOM_166, "sourceUrl", "736f7572636555726c");
        runtime_atom!(RECORD_ATOM_167, "headersUrl", "6865616465727355726c");
        runtime_atom!(RECORD_ATOM_168, "libUrl", "6c696255726c");
        runtime_atom!(RECORD_ATOM_169, "inspector", "696e73706563746f72");
        runtime_atom!(RECORD_ATOM_170, "debug", "6465627567");
        runtime_atom!(RECORD_ATOM_171, "ipv6", "69707636");
        runtime_atom!(RECORD_ATOM_172, "tls_alpn", "746c735f616c706e");
        runtime_atom!(RECORD_ATOM_173, "tls_sni", "746c735f736e69");
        runtime_atom!(RECORD_ATOM_174, "tls_ocsp", "746c735f6f637370");
        runtime_atom!(RECORD_ATOM_175, "tls", "746c73");
        runtime_atom!(
            RECORD_ATOM_176,
            "openssl_is_boringssl",
            "6f70656e73736c5f69735f626f72696e6773736c"
        );
        runtime_atom!(
            RECORD_ATOM_177,
            "cached_builtins",
            "6361636865645f6275696c74696e73"
        );
        runtime_atom!(
            RECORD_ATOM_178,
            "require_module",
            "726571756972655f6d6f64756c65"
        );
        runtime_atom!(RECORD_ATOM_179, "quic", "71756963");
        runtime_atom!(RECORD_ATOM_180, "typescript", "74797065736372697074");
    }
    pub(super) use atoms_1::*;
    mod atoms_2 {
        use super::*;
        runtime_atom!(RECORD_ATOM_181, "compact", "636f6d70616374");
        runtime_atom!(RECORD_ATOM_182, "excludeEnv", "6578636c756465456e76");
        runtime_atom!(
            RECORD_ATOM_183,
            "excludeNetwork",
            "6578636c7564654e6574776f726b"
        );
        runtime_atom!(RECORD_ATOM_184, "filename", "66696c656e616d65");
        runtime_atom!(RECORD_ATOM_185, "getReport", "6765745265706f7274");
        runtime_atom!(
            RECORD_ATOM_186,
            "reportOnFatalError",
            "7265706f72744f6e466174616c4572726f72"
        );
        runtime_atom!(
            RECORD_ATOM_187,
            "reportOnSignal",
            "7265706f72744f6e5369676e616c"
        );
        runtime_atom!(
            RECORD_ATOM_188,
            "reportOnUncaughtException",
            "7265706f72744f6e556e636175676874457863657074696f6e"
        );
        runtime_atom!(RECORD_ATOM_189, "signal", "7369676e616c");
        runtime_atom!(RECORD_ATOM_190, "writeReport", "77726974655265706f7274");
        runtime_atom!(RECORD_ATOM_191, "header", "686561646572");
        runtime_atom!(
            RECORD_ATOM_192,
            "javascriptStack",
            "6a617661736372697074537461636b"
        );
        runtime_atom!(
            RECORD_ATOM_193,
            "javascriptHeap",
            "6a61766173637269707448656170"
        );
        runtime_atom!(RECORD_ATOM_194, "nativeStack", "6e6174697665537461636b");
        runtime_atom!(
            RECORD_ATOM_195,
            "resourceUsage",
            "7265736f757263655573616765"
        );
        runtime_atom!(
            RECORD_ATOM_196,
            "uvthreadResourceUsage",
            "75767468726561645265736f757263655573616765"
        );
        runtime_atom!(RECORD_ATOM_197, "libuv", "6c69627576");
        runtime_atom!(RECORD_ATOM_198, "workers", "776f726b657273");
        runtime_atom!(
            RECORD_ATOM_199,
            "environmentVariables",
            "656e7669726f6e6d656e745661726961626c6573"
        );
        runtime_atom!(RECORD_ATOM_200, "userLimits", "757365724c696d697473");
        runtime_atom!(
            RECORD_ATOM_201,
            "sharedObjects",
            "7368617265644f626a65637473"
        );
        runtime_atom!(
            RECORD_ATOM_202,
            "reportVersion",
            "7265706f727456657273696f6e"
        );
        runtime_atom!(RECORD_ATOM_203, "event", "6576656e74");
        runtime_atom!(RECORD_ATOM_204, "trigger", "74726967676572");
        runtime_atom!(
            RECORD_ATOM_205,
            "dumpEventTime",
            "64756d704576656e7454696d65"
        );
        runtime_atom!(
            RECORD_ATOM_206,
            "dumpEventTimeStamp",
            "64756d704576656e7454696d655374616d70"
        );
        runtime_atom!(RECORD_ATOM_207, "processId", "70726f636573734964");
        runtime_atom!(RECORD_ATOM_208, "threadId", "7468726561644964");
        runtime_atom!(RECORD_ATOM_209, "cwd", "637764");
        runtime_atom!(RECORD_ATOM_210, "commandLine", "636f6d6d616e644c696e65");
        runtime_atom!(
            RECORD_ATOM_211,
            "nodejsVersion",
            "6e6f64656a7356657273696f6e"
        );
        runtime_atom!(RECORD_ATOM_212, "wordSize", "776f726453697a65");
        runtime_atom!(RECORD_ATOM_213, "arch", "61726368");
        runtime_atom!(RECORD_ATOM_214, "platform", "706c6174666f726d");
        runtime_atom!(
            RECORD_ATOM_215,
            "componentVersions",
            "636f6d706f6e656e7456657273696f6e73"
        );
        runtime_atom!(RECORD_ATOM_216, "release", "72656c65617365");
        runtime_atom!(RECORD_ATOM_217, "osName", "6f734e616d65");
        runtime_atom!(RECORD_ATOM_218, "osRelease", "6f7352656c65617365");
        runtime_atom!(RECORD_ATOM_219, "osVersion", "6f7356657273696f6e");
        runtime_atom!(RECORD_ATOM_220, "osMachine", "6f734d616368696e65");
        runtime_atom!(RECORD_ATOM_221, "stack", "737461636b");
        runtime_atom!(
            RECORD_ATOM_222,
            "errorProperties",
            "6572726f7250726f70657274696573"
        );
        runtime_atom!(RECORD_ATOM_223, "totalMemory", "746f74616c4d656d6f7279");
        runtime_atom!(
            RECORD_ATOM_224,
            "executableMemory",
            "65786563757461626c654d656d6f7279"
        );
        runtime_atom!(
            RECORD_ATOM_225,
            "totalCommittedMemory",
            "746f74616c436f6d6d69747465644d656d6f7279"
        );
        runtime_atom!(
            RECORD_ATOM_226,
            "availableMemory",
            "617661696c61626c654d656d6f7279"
        );
        runtime_atom!(
            RECORD_ATOM_227,
            "totalGlobalHandlesMemory",
            "746f74616c476c6f62616c48616e646c65734d656d6f7279"
        );
        runtime_atom!(
            RECORD_ATOM_228,
            "usedGlobalHandlesMemory",
            "75736564476c6f62616c48616e646c65734d656d6f7279"
        );
        runtime_atom!(RECORD_ATOM_229, "usedMemory", "757365644d656d6f7279");
        runtime_atom!(RECORD_ATOM_230, "heapSpaces", "68656170537061636573");
        runtime_atom!(
            RECORD_ATOM_231,
            "userCpuSeconds",
            "757365724370755365636f6e6473"
        );
        runtime_atom!(
            RECORD_ATOM_232,
            "kernelCpuSeconds",
            "6b65726e656c4370755365636f6e6473"
        );
        runtime_atom!(
            RECORD_ATOM_233,
            "cpuConsumptionPercent",
            "637075436f6e73756d7074696f6e50657263656e74"
        );
        runtime_atom!(RECORD_ATOM_234, "maxRss", "6d6178527373");
        runtime_atom!(RECORD_ATOM_235, "fsActivity", "66734163746976697479");
        runtime_atom!(
            RECORD_ATOM_236,
            "core_file_size_blocks",
            "636f72655f66696c655f73697a655f626c6f636b73"
        );
        runtime_atom!(
            RECORD_ATOM_237,
            "data_size_kbytes",
            "646174615f73697a655f6b6279746573"
        );
        runtime_atom!(
            RECORD_ATOM_238,
            "file_size_blocks",
            "66696c655f73697a655f626c6f636b73"
        );
        runtime_atom!(RECORD_ATOM_239, "variables", "7661726961626c6573");
        runtime_atom!(
            RECORD_ATOM_240,
            "target_defaults",
            "7461726765745f64656661756c7473"
        );
        runtime_atom!(RECORD_ATOM_241, "target_arch", "7461726765745f61726368");
        runtime_atom!(RECORD_ATOM_242, "host_arch", "686f73745f61726368");
        runtime_atom!(
            RECORD_ATOM_243,
            "node_module_version",
            "6e6f64655f6d6f64756c655f76657273696f6e"
        );
        runtime_atom!(
            RECORD_ATOM_244,
            "node_shared_openssl",
            "6e6f64655f7368617265645f6f70656e73736c"
        );
        runtime_atom!(
            RECORD_ATOM_245,
            "node_use_openssl",
            "6e6f64655f7573655f6f70656e73736c"
        );
        runtime_atom!(
            RECORD_ATOM_246,
            "node_use_node_code_cache",
            "6e6f64655f7573655f6e6f64655f636f64655f6361636865"
        );
        runtime_atom!(
            RECORD_ATOM_247,
            "node_use_node_snapshot",
            "6e6f64655f7573655f6e6f64655f736e617073686f74"
        );
        runtime_atom!(
            RECORD_ATOM_248,
            "v8_enable_i18n_support",
            "76385f656e61626c655f6931386e5f737570706f7274"
        );
        runtime_atom!(
            RECORD_ATOM_249,
            "v8_enable_pointer_compression",
            "76385f656e61626c655f706f696e7465725f636f6d7072657373696f6e"
        );
        runtime_atom!(
            RECORD_ATOM_250,
            "uv_parent_path",
            "75765f706172656e745f70617468"
        );
        runtime_atom!(RECORD_ATOM_251, "cflags", "63666c616773");
        runtime_atom!(RECORD_ATOM_252, "conditions", "636f6e646974696f6e73");
        runtime_atom!(RECORD_ATOM_253, "defines", "646566696e6573");
        runtime_atom!(RECORD_ATOM_254, "include_dirs", "696e636c7564655f64697273");
        runtime_atom!(RECORD_ATOM_255, "libraries", "6c6962726172696573");
        runtime_atom!(
            RECORD_ATOM_256,
            "default_configuration",
            "64656661756c745f636f6e66696775726174696f6e"
        );
        runtime_atom!(
            RECORD_ATOM_257,
            "configurations",
            "636f6e66696775726174696f6e73"
        );
        runtime_atom!(RECORD_ATOM_258, "Release", "52656c65617365");
    }
    pub(super) use atoms_2::*;
}
mod records_0 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_V026,
        untyped,
        147416678,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_0, RECORD_ATOM_1],
        realm = ["SubtleCrypto"]
    );
    runtime_layout!(
        RECORD_F0_0,
        untyped,
        1884088260,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_2, RECORD_ATOM_3],
        realm = ["node:better-sqlite3"]
    );
    runtime_layout!(
        RECORD_F6_0,
        untyped,
        996254904,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_6],
        realm = ["node:http", "node:https"]
    );
    runtime_layout!(
        RECORD_F7_0,
        untyped,
        419460179,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_7,
            RECORD_ATOM_8,
            RECORD_ATOM_9,
            RECORD_ATOM_10,
            RECORD_ATOM_11
        ],
        realm = ["node:http", "node:https"]
    );
    runtime_layout!(
        RECORD_F13_0,
        untyped,
        3837185475,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_12],
        realm = ["node:http", "node:https"]
    );
    runtime_layout!(
        RECORD_F17_0,
        untyped,
        3646424415,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_13,
            RECORD_ATOM_14,
            RECORD_ATOM_12,
            RECORD_ATOM_15,
            RECORD_ATOM_16,
            RECORD_ATOM_4,
            RECORD_ATOM_8
        ],
        realm = ["node:http", "node:https"]
    );
    runtime_layout!(
        RECORD_F20_0,
        untyped,
        3774555503,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_4, RECORD_ATOM_8, RECORD_ATOM_17, RECORD_ATOM_18],
        realm = ["node:net"]
    );
    runtime_layout!(
        RECORD_F29_0,
        untyped,
        1341208471,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_9, RECORD_ATOM_21],
        realm = [
            "node:@parcel/watcher",
            "node:@parcel/watcher-darwin-arm64",
            "node:@parcel/watcher-darwin-x64",
            "node:@parcel/watcher-linux-arm64-glibc",
            "node:@parcel/watcher-linux-arm64-musl",
            "node:@parcel/watcher-linux-x64-glibc",
            "node:@parcel/watcher-linux-x64-musl",
            "node:@parcel/watcher-win32-arm64",
            "node:@parcel/watcher-win32-x64"
        ]
    );
    runtime_layout!(
        RECORD_F30_0,
        untyped,
        4175759692,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_22,
            RECORD_ATOM_23,
            RECORD_ATOM_24,
            RECORD_ATOM_25,
            RECORD_ATOM_26
        ],
        realm = ["node:sharp"]
    );
}
pub use records_0::*;
mod records_1 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_F31_0,
        untyped,
        1686908884,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_22,
            RECORD_ATOM_23,
            RECORD_ATOM_24,
            RECORD_ATOM_25,
            RECORD_ATOM_27,
            RECORD_ATOM_28
        ],
        realm = ["node:sharp"]
    );
    runtime_layout!(
        RECORD_F37_0,
        untyped,
        2793900052,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_4, RECORD_ATOM_17, RECORD_ATOM_8],
        realm = ["node:ws"]
    );
    runtime_layout!(
        RECORD_F327_0,
        untyped,
        2291968891,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [ATOM_25, RECORD_ATOM_30, RECORD_ATOM_31, RECORD_ATOM_32],
        realm = [
            "Object.getOwnPropertyDescriptor",
            "Object.getOwnPropertyDescriptors",
            "Reflect.getOwnPropertyDescriptor"
        ]
    );
    runtime_layout!(
        RECORD_F328_0,
        untyped,
        3554348087,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_33,
            RECORD_ATOM_34,
            RECORD_ATOM_31,
            RECORD_ATOM_32
        ],
        realm = [
            "Object.getOwnPropertyDescriptor",
            "Object.getOwnPropertyDescriptors",
            "Reflect.getOwnPropertyDescriptor"
        ]
    );
    runtime_layout!(
        RECORD_F411_0,
        untyped,
        3087881057,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_35,
            RECORD_ATOM_36,
            RECORD_ATOM_37,
            RECORD_ATOM_38,
            RECORD_ATOM_39,
            RECORD_ATOM_40,
            RECORD_ATOM_41,
            RECORD_ATOM_42,
            RECORD_ATOM_43,
            RECORD_ATOM_44,
            RECORD_ATOM_45,
            RECORD_ATOM_46,
            RECORD_ATOM_47,
            RECORD_ATOM_48
        ],
        realm = ["process.versions", "node:process.versions"]
    );
    runtime_layout!(
        RECORD_F412_0,
        untyped,
        754460819,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_49,
            RECORD_ATOM_50,
            RECORD_ATOM_51,
            RECORD_ATOM_52,
            RECORD_ATOM_53
        ],
        realm = ["node:os"]
    );
    runtime_layout!(
        RECORD_F413_0,
        untyped,
        2389792640,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_54, RECORD_ATOM_55, RECORD_ATOM_56],
        realm = ["node:os"]
    );
    runtime_layout!(
        RECORD_F414_0,
        untyped,
        2296314286,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_57,
            RECORD_ATOM_58,
            RECORD_ATOM_59,
            RECORD_ATOM_60,
            RECORD_ATOM_61
        ],
        realm = ["node:os"]
    );
    runtime_layout!(
        RECORD_F418_0,
        untyped,
        814018159,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_62,
            RECORD_ATOM_63,
            RECORD_ATOM_64,
            RECORD_ATOM_65,
            RECORD_ATOM_12
        ],
        realm = ["node:path", "node:path/posix", "node:path/win32"]
    );
    runtime_layout!(
        RECORD_F426_0,
        untyped,
        1617101137,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_52, RECORD_ATOM_66, RECORD_ATOM_67],
        realm = [
            "Performance.prototype",
            "node:perf_hooks",
            "node:worker_threads.Worker"
        ]
    );
    runtime_layout!(
        RECORD_F427_0,
        untyped,
        3587014428,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_68, RECORD_ATOM_69, RECORD_ATOM_70],
        realm = ["Performance.prototype", "node:perf_hooks"]
    );
    runtime_layout!(
        RECORD_F429_0,
        untyped,
        547262760,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_12,
            RECORD_ATOM_71,
            RECORD_ATOM_72,
            RECORD_ATOM_73,
            RECORD_ATOM_74,
            RECORD_ATOM_75,
            RECORD_ATOM_76,
            RECORD_ATOM_77,
            RECORD_ATOM_78,
            RECORD_ATOM_79,
            RECORD_ATOM_80
        ],
        realm = ["Performance.prototype", "node:perf_hooks"]
    );
}
pub use records_1::*;
mod records_2 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_F430_0,
        untyped,
        1240421606,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_81, RECORD_ATOM_82, RECORD_ATOM_83],
        realm = ["Performance.prototype", "node:perf_hooks"]
    );
    runtime_layout!(
        RECORD_F434_0,
        untyped,
        2947091701,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_84,
            RECORD_ATOM_85,
            RECORD_ATOM_86,
            RECORD_ATOM_87
        ],
        realm = ["node:perry/ui"]
    );
    runtime_layout!(
        RECORD_F470_0,
        untyped,
        839821955,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_88, ATOM_25],
        realm = ["Promise.allSettled"]
    );
    runtime_layout!(
        RECORD_F471_0,
        untyped,
        1664731420,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_88, RECORD_ATOM_89],
        realm = ["Promise.allSettled"]
    );
    runtime_layout!(
        RECORD_F473_0,
        untyped,
        2223484983,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_90, RECORD_ATOM_91, RECORD_ATOM_92],
        realm = ["Promise.withResolvers"]
    );
    runtime_layout!(
        RECORD_F483_0,
        untyped,
        154682365,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_12,
            RECORD_ATOM_93,
            RECORD_ATOM_94,
            RECORD_ATOM_95,
            RECORD_ATOM_96
        ],
        realm = ["node:readline", "node:readline/promises"]
    );
    runtime_layout!(
        RECORD_F487_0,
        untyped,
        996372962,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_97,
            RECORD_ATOM_98,
            RECORD_ATOM_99,
            RECORD_ATOM_100
        ],
        realm = ["node:perry/ui", "node:perry/ios"]
    );
    runtime_layout!(
        RECORD_F568_0,
        untyped,
        3810207697,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_101, RECORD_ATOM_102],
        realm = ["node:readline", "node:readline/promises"]
    );
    runtime_layout!(
        RECORD_PCHECKED031,
        3043344325,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [],
        realm = ["process", "node:module", "node:zlib"]
    );
    runtime_layout!(
        RECORD_U610,
        untyped,
        3223841758,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_103,
            RECORD_ATOM_23,
            RECORD_ATOM_24,
            RECORD_ATOM_104
        ],
        realm = ["node:perry/ui"]
    );
    runtime_layout!(
        RECORD_U613,
        untyped,
        3010792491,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_23,
            RECORD_ATOM_24,
            RECORD_ATOM_105,
            RECORD_ATOM_106,
            RECORD_ATOM_107,
            RECORD_ATOM_108,
            RECORD_ATOM_109,
            RECORD_ATOM_110,
            RECORD_ATOM_111,
            RECORD_ATOM_112,
            RECORD_ATOM_113,
            RECORD_ATOM_114,
            RECORD_ATOM_115,
            RECORD_ATOM_116,
            RECORD_ATOM_117,
            RECORD_ATOM_118,
            RECORD_ATOM_119,
            RECORD_ATOM_120,
            RECORD_ATOM_121,
            RECORD_ATOM_122
        ],
        realm = ["node:perry/ui", "node:perry/ios"]
    );
    runtime_layout!(
        RECORD_Q435_0,
        untyped,
        914212842,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_123,
            RECORD_ATOM_124,
            RECORD_ATOM_125,
            RECORD_ATOM_126,
            RECORD_ATOM_127,
            RECORD_ATOM_128,
            RECORD_ATOM_129,
            RECORD_ATOM_130,
            RECORD_ATOM_131,
            RECORD_ATOM_132,
            RECORD_ATOM_133,
            RECORD_ATOM_134,
            RECORD_ATOM_135,
            RECORD_ATOM_136,
            RECORD_ATOM_137,
            RECORD_ATOM_138
        ],
        realm = ["process"]
    );
}
pub use records_2::*;
mod records_3 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_Q436_0,
        untyped,
        1355075821,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_49, RECORD_ATOM_139],
        realm = ["process", "node:worker_threads.Worker"]
    );
    runtime_layout!(
        RECORD_Q439_0,
        untyped,
        204330772,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_140,
            RECORD_ATOM_141,
            RECORD_ATOM_142,
            RECORD_ATOM_143,
            RECORD_ATOM_144
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q440_0,
        untyped,
        257971323,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_145, RECORD_ATOM_146, RECORD_ATOM_147],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q441_0,
        untyped,
        2648632556,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_148, RECORD_ATOM_149],
        realm = ["process"]
    );
    runtime_layout!(RECORD_Q443_0, untyped, 2336469566, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [RECORD_ATOM_150, RECORD_ATOM_151 => 2, RECORD_ATOM_152 => 2, RECORD_ATOM_153 => 26, RECORD_ATOM_154 => 26], realm = ["node:module"]);
    runtime_layout!(
        RECORD_Q448_0,
        untyped,
        2684344272,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_155, RECORD_ATOM_156, RECORD_ATOM_157],
        realm = ["node:module"]
    );
    runtime_layout!(
        RECORD_Q449_0,
        untyped,
        2975157020,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_88, RECORD_ATOM_158],
        realm = ["node:module"]
    );
    runtime_layout!(RECORD_Q450_0, untyped, 3454063982, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [RECORD_ATOM_159 => 2], realm = ["node:module"]);
    runtime_layout!(
        RECORD_Q451_0,
        untyped,
        2962694443,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_91, RECORD_ATOM_160],
        realm = ["node:module"]
    );
    runtime_layout!(
        RECORD_Q452_0,
        untyped,
        4121326399,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_161, RECORD_ATOM_22],
        realm = ["node:module"]
    );
    runtime_layout!(
        RECORD_Q453_0,
        untyped,
        1711199875,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_22, RECORD_ATOM_162],
        realm = ["node:module"]
    );
    runtime_layout!(
        RECORD_Q454_0,
        untyped,
        3121771641,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_163],
        realm = ["node:module"]
    );
}
pub use records_3::*;
mod records_4 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_Q455_0,
        untyped,
        2522014627,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_22],
        realm = ["node:module"]
    );
    runtime_layout!(
        RECORD_Q456_0,
        untyped,
        3697522284,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_164, RECORD_ATOM_165],
        realm = ["process"]
    );
    #[cfg(windows)]
    runtime_layout!(
        RECORD_Q457_0,
        untyped,
        2041378203,
        1,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_12,
            RECORD_ATOM_166,
            RECORD_ATOM_167,
            RECORD_ATOM_168
        ],
        realm = ["process"]
    );
    #[cfg(not(windows))]
    runtime_layout!(
        RECORD_Q457_0,
        untyped,
        2041378203,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_12, RECORD_ATOM_166, RECORD_ATOM_167],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q458_0,
        untyped,
        1384228440,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_169,
            RECORD_ATOM_170,
            RECORD_ATOM_38,
            RECORD_ATOM_171,
            RECORD_ATOM_172,
            RECORD_ATOM_173,
            RECORD_ATOM_174,
            RECORD_ATOM_175,
            RECORD_ATOM_176,
            RECORD_ATOM_177,
            RECORD_ATOM_178,
            RECORD_ATOM_179,
            RECORD_ATOM_180
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q459_0,
        untyped,
        4034803717,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_181,
            RECORD_ATOM_158,
            RECORD_ATOM_182,
            RECORD_ATOM_183,
            RECORD_ATOM_184,
            RECORD_ATOM_185,
            RECORD_ATOM_186,
            RECORD_ATOM_187,
            RECORD_ATOM_188,
            RECORD_ATOM_189,
            RECORD_ATOM_190
        ],
        realm = ["process"]
    );
    #[cfg(windows)]
    runtime_layout!(
        RECORD_Q460_0,
        untyped,
        895290090,
        1,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_191,
            RECORD_ATOM_192,
            RECORD_ATOM_193,
            RECORD_ATOM_194,
            RECORD_ATOM_195,
            RECORD_ATOM_196,
            RECORD_ATOM_197,
            RECORD_ATOM_198,
            RECORD_ATOM_199,
            RECORD_ATOM_201
        ],
        realm = ["process"]
    );
    #[cfg(not(windows))]
    runtime_layout!(
        RECORD_Q460_0,
        untyped,
        895290090,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_191,
            RECORD_ATOM_192,
            RECORD_ATOM_193,
            RECORD_ATOM_194,
            RECORD_ATOM_195,
            RECORD_ATOM_196,
            RECORD_ATOM_197,
            RECORD_ATOM_198,
            RECORD_ATOM_199,
            RECORD_ATOM_200,
            RECORD_ATOM_201
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q461_0,
        untyped,
        288090042,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_202,
            RECORD_ATOM_203,
            RECORD_ATOM_204,
            RECORD_ATOM_184,
            RECORD_ATOM_205,
            RECORD_ATOM_206,
            RECORD_ATOM_207,
            RECORD_ATOM_208,
            RECORD_ATOM_209,
            RECORD_ATOM_210,
            RECORD_ATOM_211,
            RECORD_ATOM_212,
            RECORD_ATOM_213,
            RECORD_ATOM_214,
            RECORD_ATOM_215,
            RECORD_ATOM_216,
            RECORD_ATOM_217,
            RECORD_ATOM_218,
            RECORD_ATOM_219,
            RECORD_ATOM_220,
            RECORD_ATOM_7
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q462_0,
        untyped,
        2509425568,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_13, RECORD_ATOM_221, RECORD_ATOM_222],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q463_0,
        untyped,
        2920473865,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_223,
            RECORD_ATOM_224,
            RECORD_ATOM_225,
            RECORD_ATOM_226,
            RECORD_ATOM_227,
            RECORD_ATOM_228,
            RECORD_ATOM_229,
            RECORD_ATOM_230
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q464_0,
        untyped,
        3656543666,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_231,
            RECORD_ATOM_232,
            RECORD_ATOM_233,
            RECORD_ATOM_140,
            RECORD_ATOM_234,
            RECORD_ATOM_235
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q465_0,
        untyped,
        3911669202,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_231, RECORD_ATOM_232, RECORD_ATOM_233],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q466_0,
        untyped,
        2268812293,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_236, RECORD_ATOM_237, RECORD_ATOM_238],
        realm = ["process"]
    );
}
pub use records_4::*;
mod records_5 {
    use super::record_atoms::*;
    use super::*;
    runtime_layout!(
        RECORD_Q467_0,
        untyped,
        4093308011,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_35,
            RECORD_ATOM_36,
            RECORD_ATOM_38,
            RECORD_ATOM_37
        ],
        realm = ["process"]
    );
    runtime_layout!(
        RECORD_Q468_0,
        untyped,
        3287178357,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_239, RECORD_ATOM_240],
        realm = ["process.config", "node:process.config"]
    );
    runtime_layout!(
        RECORD_Q468_1,
        untyped,
        3035196643,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_241,
            RECORD_ATOM_242,
            RECORD_ATOM_243,
            RECORD_ATOM_244,
            RECORD_ATOM_245,
            RECORD_ATOM_246,
            RECORD_ATOM_247,
            RECORD_ATOM_248,
            RECORD_ATOM_249,
            RECORD_ATOM_250
        ],
        realm = ["process.config", "node:process.config"]
    );
    runtime_layout!(
        RECORD_Q468_2,
        untyped,
        769670489,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [
            RECORD_ATOM_251,
            RECORD_ATOM_252,
            RECORD_ATOM_253,
            RECORD_ATOM_254,
            RECORD_ATOM_255,
            RECORD_ATOM_256,
            RECORD_ATOM_257
        ],
        realm = ["process.config", "node:process.config"]
    );
    runtime_layout!(
        RECORD_Q468_3,
        untyped,
        1525091791,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_258],
        realm = ["process.config", "node:process.config"]
    );
}
pub use records_5::*;
