# UniFFI + JNA native bridge
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-dontwarn java.awt.**
-dontwarn javax.naming.**
-dontwarn com.sun.jna.**

-keep class com.snapsave.core.** { *; }
-keepclassmembers class com.snapsave.core.** { *; }

# Keep Biometric & Coroutines
-keep class androidx.biometric.** { *; }
-keepclassmembers class * implements kotlinx.coroutines.CoroutineExceptionHandler { *; }

# Strip debug logs in release
-assumenosideeffects class android.util.Log {
    public static boolean isLoggable(java.lang.String, int);
    public static int v(...);
    public static int d(...);
    public static int i(...);
}
