/*
 * Detect a newer, usable host GTK without pkg-config or development files.
 * The application uses the 4.14 ABI and has a complete bundled fallback.
 */
#include <dlfcn.h>
#include <stddef.h>

typedef unsigned int (*version_fn)(void);

int main(void) {
    void *gtk = dlopen("libgtk-4.so.1", RTLD_LAZY | RTLD_LOCAL);
    if (gtk == NULL)
        return 1;

    version_fn major = (version_fn)dlsym(gtk, "gtk_get_major_version");
    version_fn minor = (version_fn)dlsym(gtk, "gtk_get_minor_version");
    return major != NULL && minor != NULL && major() == 4 && minor() >= 24 ? 0 : 1;
}
