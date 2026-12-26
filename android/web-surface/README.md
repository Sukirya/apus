# Optional Android artifact preview

Compile dev/apus/ArtifactPreview.java into an Android host that opts in. On the UI thread create an ArtifactPreview with a parent ViewGroup and layout bounds, call show(html) for each replacement, and close it when the owner unmounts. The default Apus APK does not include this source set.

Content is a data document with inline CSS and data images. JavaScript, navigation, downloads, file and content access, subframes and network requests are disabled. The preview exposes no host bridge. This component relies on the system WebView and does not provide a separate operating-system sandbox.

Compile with javac -source 8 -target 8 -bootclasspath android.jar -d classes dev/apus/ArtifactPreview.java using the SDK 35 platform jar. Device verification should cover a data image, a blocked external image, an inert script, a blocked link and destruction of the parent.
