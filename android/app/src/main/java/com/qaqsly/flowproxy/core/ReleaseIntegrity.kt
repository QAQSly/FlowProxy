package com.qaqsly.flowproxy.core

import java.io.File
import java.security.MessageDigest

internal object ReleaseIntegrity {
    private val sha256 = Regex("sha256:[0-9a-fA-F]{64}")
    fun validDigest(value: String) = sha256.matches(value)

    fun checkDigest(file: File, expected: String) {
        require(validDigest(expected)) { "发布包缺少有效 SHA-256" }
        val md = MessageDigest.getInstance("SHA-256")
        file.inputStream().buffered().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buffer)
                if (n == -1) break
                md.update(buffer, 0, n)
            }
        }
        val actual = md.digest().joinToString("") { "%02x".format(it) }
        check(file.length() > 0 && actual.equals(expected.substringAfter(':'), ignoreCase = true)) {
            "APK 校验失败，已取消安装"
        }
    }
}
