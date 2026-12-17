Background tasks on macOS, iOS, tvOS and visionOS run their handler on the main thread; before, the handler was never found. ImageGallery decodes remote images off the main thread.
