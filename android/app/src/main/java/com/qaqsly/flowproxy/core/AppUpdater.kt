package com.qaqsly.flowproxy.core

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.content.FileProvider
import com.qaqsly.flowproxy.BuildConfig
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.net.InetSocketAddress
import java.net.Proxy
import java.util.concurrent.TimeUnit

data class AndroidUpdateInfo(
    val latestVersion: String,
    val apkDownloadUrl: String?,
    val digest: String?,
    val releaseNotes: String
)

object AppUpdater {
    val CURRENT_VERSION = BuildConfig.VERSION_NAME
    private const val RELEASES_API = "https://api.github.com/repos/QAQSly/FlowProxy/releases/latest"

    private fun parseSemver(v: String): Triple<Int, Int, Int> {
        val parts = v.trim().trimStart('v', 'V').split(".").map { it.toIntOrNull() ?: 0 }
        return Triple(parts.getOrElse(0) { 0 }, parts.getOrElse(1) { 0 }, parts.getOrElse(2) { 0 })
    }

    private fun isNewer(latest: String, current: String): Boolean {
        val (a1, a2, a3) = parseSemver(latest)
        val (b1, b2, b3) = parseSemver(current)
        return when {
            a1 != b1 -> a1 > b1
            a2 != b2 -> a2 > b2
            else -> a3 > b3
        }
    }

    private fun buildClient(proxyPort: Int, useProxy: Boolean, readTimeoutSec: Long): OkHttpClient {
        val b = OkHttpClient.Builder()
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(readTimeoutSec, TimeUnit.SECONDS)
        if (useProxy) {
            b.proxy(Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", proxyPort)))
        }
        return b.build()
    }

    fun checkLatest(proxyPort: Int, useProxy: Boolean): AndroidUpdateInfo? {
        val req = Request.Builder()
            .url(RELEASES_API)
            .header("User-Agent", "FlowProxy-Android/$CURRENT_VERSION")
            .build()
        buildClient(proxyPort, useProxy, 12).newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("GitHub API 状态码: ${resp.code}")
            val j = JSONObject(resp.body?.string() ?: "{}")
            val tag = j.optString("tag_name", "")
            if (tag.isEmpty() || !isNewer(tag, CURRENT_VERSION)) return null
            val notes = j.optString("body", "").lines().take(5).joinToString("\n")
            val assets = j.optJSONArray("assets")
            var apkUrl: String? = null
            var digest: String? = null
            if (assets != null) {
                for (i in 0 until assets.length()) {
                    val a = assets.getJSONObject(i)
                    if (a.optString("name") == "FlowProxy-android-arm64.apk") {
                        apkUrl = a.optString("browser_download_url", "")
                        digest = a.optString("digest")
                        break
                    }
                }
            }
            return AndroidUpdateInfo(tag, apkUrl, digest, notes)
        }
    }

    fun downloadAndInstallApk(context: Context, info: AndroidUpdateInfo, proxyPort: Int, useProxy: Boolean) {
        val apkUrl = requireNotNull(info.apkDownloadUrl)
        val digest = requireNotNull(info.digest?.takeIf { ReleaseIntegrity.validDigest(it) }) {
            "发布包缺少有效 SHA-256，已取消安装"
        }
        require(apkUrl.startsWith("https://github.com/QAQSly/FlowProxy/releases/download/"))
        val req = Request.Builder()
            .url(apkUrl)
            .header("User-Agent", "FlowProxy-Android/$CURRENT_VERSION")
            .build()
        val dir = File(context.cacheDir, "updates").apply { mkdirs() }
        dir.listFiles()?.filter { System.currentTimeMillis() - it.lastModified() > 86_400_000L }
            ?.forEach { it.delete() }
        val outFile = File.createTempFile("FlowProxy-", ".apk", dir)
        try {
            buildClient(proxyPort, useProxy, 180).newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) throw IllegalStateException("下载 APK 失败: HTTP ${resp.code}")
                val body = resp.body ?: throw IllegalStateException("下载响应为空")
                outFile.outputStream().use { out -> body.byteStream().copyTo(out) }
            }
            ReleaseIntegrity.checkDigest(outFile, digest)
            checkPackage(context, outFile)
            openInstaller(context, outFile)
        } catch (e: Exception) {
            outFile.delete()
            throw e
        }
    }

    @Suppress("DEPRECATION")
    private fun checkPackage(context: Context, apk: File) {
        val pm = context.packageManager
        val flags = PackageManager.GET_SIGNING_CERTIFICATES
        val current = pm.getPackageInfo(context.packageName, flags)
        val candidate = checkNotNull(pm.getPackageArchiveInfo(apk.absolutePath, flags)) { "安装包无效" }
        check(candidate.packageName == current.packageName && candidate.longVersionCode > current.longVersionCode) {
            "安装包身份或版本不符"
        }
        val installed = current.signingInfo?.apkContentsSigners?.toSet().orEmpty()
        check(installed.isNotEmpty() && candidate.signingInfo?.apkContentsSigners?.toSet() == installed) {
            "安装包签名与当前应用不符"
        }
    }

    private fun openInstaller(context: Context, outFile: File) {
        val uri = FileProvider.getUriForFile(
            context,
            "${context.packageName}.fileprovider",
            outFile
        )
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(intent)
    }
}
