package dev.nexrelay.sender

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.text.Editable
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.webkit.MimeTypeMap
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.Switch
import android.widget.TextView
import androidx.core.content.FileProvider
import com.journeyapps.barcodescanner.ScanOptions
import java.io.File

class SenderActivity : Activity() {
    companion object {
        private const val REQ_SCAN_QR = 101
        private const val REQ_PICK_FILES = 102
        private const val REQ_PICK_TREE = 103
        private const val PAIR_PREFIX = "nexrelay-pair:"
    }

    private enum class MainTab { HOME, SEND, CLIPBOARD, FILES_SYNC, DEVICES }
    private enum class HomeSub { OVERVIEW, INBOX }
    private enum class FilesSub { PHONE_FILES, FOLDER_SYNC, DOWNLOADS }

    private lateinit var engine: RelayEngine
    private var tab = MainTab.HOME
    private var homeSub = HomeSub.OVERVIEW
    private var filesSub = FilesSub.PHONE_FILES

    private lateinit var headerStatusPill: TextView
    private lateinit var activeTransferCard: LinearLayout
    private lateinit var activeTransferText: TextView
    private lateinit var activeTransferBar: ProgressBar
    private lateinit var activeCancelBtn: Button
    private lateinit var bannerText: TextView
    private lateinit var contentScroll: ScrollView
    private lateinit var contentContainer: LinearLayout
    private val navButtons = mutableMapOf<MainTab, Button>()

    // Shared UI state
    private var pendingShareUris: List<Uri> = emptyList()
    private var pendingShareText: String? = null
    private var inboxSearch: String = ""
    private var inboxCategory: String = "All"
    private var noteDraft: String = ""
    private var syncPcDraft: String = ""
    private var dlUrlDraft: String = ""
    private var dlNameDraft: String = ""
    private var dlDoneDraft: String = "0"
    private var dlTotalDraft: String = ""
    private var dlResumableDraft: Boolean = false
    private var manualIpDraft: String = ""

    private val observer: () -> Unit = { render() }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun cardDrawable(bg: Int = Color.parseColor("#1E293B"), stroke: Int = Color.parseColor("#334155"), radiusDp: Int = 12): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            setStroke(dp(1), stroke)
            cornerRadius = dp(radiusDp).toFloat()
        }
    }

    private fun pillDrawable(bg: Int): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            cornerRadius = dp(20).toFloat()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        engine = (application as NexRelayApp).engine
        manualIpDraft = engine.getManualPeerIp()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 100)
        }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#0F172A"))
            setPadding(0, dp(28), 0, 0)
        }

        // Top Header
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16), dp(8), dp(16), dp(8))
        }
        header.addView(TextView(this).apply {
            text = "NexRelay"
            textSize = 22f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
        }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))

        headerStatusPill = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.WHITE)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener {
                tab = MainTab.DEVICES
                render()
            }
        }
        header.addView(headerStatusPill)
        root.addView(header)

        // Banner
        bannerText = TextView(this).apply {
            textSize = 13f
            setPadding(dp(16), dp(6), dp(16), dp(6))
            visibility = View.GONE
        }
        root.addView(bannerText)

        // Active transfer progress bar
        activeTransferCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(Color.parseColor("#172554"), Color.parseColor("#2563EB"), 10)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            visibility = View.GONE
        }
        val activeRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        activeTransferText = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.WHITE)
        }
        activeCancelBtn = Button(this).apply {
            text = "Cancel"
            textSize = 12f
            setOnClickListener { engine.cancelActiveTransfer() }
        }
        activeRow.addView(activeTransferText, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        activeRow.addView(activeCancelBtn)
        activeTransferBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
        }
        activeTransferCard.addView(activeRow)
        activeTransferCard.addView(activeTransferBar)
        root.addView(activeTransferCard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { setMargins(dp(14), dp(4), dp(14), dp(4)) })

        // Main Scrollable Workspace
        contentScroll = ScrollView(this).apply { isFillViewport = true }
        contentContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(14), dp(8), dp(14), dp(16))
        }
        contentScroll.addView(contentContainer)
        root.addView(contentScroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))

        // Bottom Navigation Bar
        val bottomNav = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(Color.parseColor("#1E293B"))
            setPadding(dp(4), dp(6), dp(4), dp(10))
        }
        val tabs = listOf(
            MainTab.HOME to "Home",
            MainTab.SEND to "Send",
            MainTab.CLIPBOARD to "Clipboard",
            MainTab.FILES_SYNC to "Files & Sync",
            MainTab.DEVICES to "Devices"
        )
        for ((t, label) in tabs) {
            val btn = Button(this).apply {
                text = label
                textSize = 11f
                isAllCaps = false
                minHeight = dp(48)
                setPadding(dp(2), dp(6), dp(2), dp(6))
                setOnClickListener {
                    tab = t
                    render()
                }
            }
            navButtons[t] = btn
            bottomNav.addView(btn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        }
        root.addView(bottomNav)

        setContentView(root)
        handleIncomingIntent(intent)
        engine.addObserver(observer)
        render()
    }

    override fun onDestroy() {
        engine.removeObserver(observer)
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIncomingIntent(intent)
        render()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        engine.setWindowFocused(hasFocus)
    }

    private fun handleIncomingIntent(intent: Intent?) {
        intent ?: return
        when (intent.action) {
            Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                val uri = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
                if (uri != null) {
                    pendingShareUris = listOf(uri)
                    pendingShareText = null
                    tab = MainTab.SEND
                } else if (!text.isNullOrBlank()) {
                    pendingShareText = text
                    noteDraft = text
                    pendingShareUris = emptyList()
                    tab = MainTab.SEND
                }
                if (engine.peerJson != null) engine.probePeer()
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                val uris = intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM) ?: arrayListOf()
                if (uris.isNotEmpty()) {
                    pendingShareUris = uris
                    pendingShareText = null
                    tab = MainTab.SEND
                    if (engine.peerJson != null) engine.probePeer()
                }
            }
        }
    }

    private fun render() {
        val state = engine.deviceStateLabel()
        val peerLabel = if (engine.peerJson != null) engine.peerName.ifBlank { "My PC" } else "No device"
        headerStatusPill.text = "$peerLabel · $state"
        val pillColor = when {
            state.startsWith("Reachable") -> Color.parseColor("#15803D")
            state.startsWith("Listening") -> Color.parseColor("#B45309")
            else -> Color.parseColor("#334155")
        }
        headerStatusPill.background = pillDrawable(pillColor)

        val err = engine.errorMessage
        val status = engine.statusMessage
        when {
            err.isNotBlank() -> {
                bannerText.text = err
                bannerText.setTextColor(Color.parseColor("#FECACA"))
                bannerText.setBackgroundColor(Color.parseColor("#7F1D1D"))
                bannerText.visibility = View.VISIBLE
            }
            status.isNotBlank() -> {
                bannerText.text = status
                bannerText.setTextColor(Color.parseColor("#BBF7D0"))
                bannerText.setBackgroundColor(Color.parseColor("#14532D"))
                bannerText.visibility = View.VISIBLE
            }
            else -> bannerText.visibility = View.GONE
        }

        if (engine.activeTransferId != 0L) {
            activeTransferCard.visibility = View.VISIBLE
            val pct = if (engine.activeTotal > 0L) {
                ((engine.activeTransferred * 100L) / engine.activeTotal).toInt().coerceIn(0, 100)
            } else 0
            activeTransferText.text = "${engine.activeTransferLabel} (${engine.formatBytes(engine.activeTransferred)} / ${engine.formatBytes(engine.activeTotal)})"
            activeTransferBar.isIndeterminate = engine.activeTotal <= 0L
            activeTransferBar.progress = pct
        } else {
            activeTransferCard.visibility = View.GONE
        }

        for ((t, btn) in navButtons) {
            val active = (t == tab)
            btn.setBackgroundColor(if (active) Color.parseColor("#2563EB") else Color.TRANSPARENT)
            btn.setTextColor(if (active) Color.WHITE else Color.parseColor("#94A3B8"))
        }

        contentContainer.removeAllViews()
        when (tab) {
            MainTab.HOME -> renderHomeOrInbox()
            MainTab.SEND -> renderSend()
            MainTab.CLIPBOARD -> renderClipboard()
            MainTab.FILES_SYNC -> renderFilesAndSync()
            MainTab.DEVICES -> renderDevices()
        }
    }

    private fun addSectionTitle(title: String) {
        contentContainer.addView(TextView(this).apply {
            text = title
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            setPadding(0, dp(4), 0, dp(8))
        })
    }

    private fun makeCard(block: LinearLayout.() -> Unit): LinearLayout {
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable()
            setPadding(dp(14), dp(12), dp(14), dp(12))
            block()
        }.also {
            contentContainer.addView(it, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(10) })
        }
    }

    private fun makePrimaryButton(label: String, onClick: () -> Unit): Button {
        return Button(this).apply {
            text = label
            isAllCaps = false
            setTextColor(Color.WHITE)
            background = pillDrawable(Color.parseColor("#2563EB"))
            minHeight = dp(46)
            setPadding(dp(14), dp(8), dp(14), dp(8))
            setOnClickListener { onClick() }
        }
    }

    private fun makeSecondaryButton(label: String, onClick: () -> Unit): Button {
        return Button(this).apply {
            text = label
            isAllCaps = false
            setTextColor(Color.parseColor("#E2E8F0"))
            background = cardDrawable(Color.parseColor("#334155"), Color.parseColor("#475569"), 10)
            minHeight = dp(42)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { onClick() }
        }
    }

    private fun renderHomeOrInbox() {
        // Sub-switch: Home | Inbox
        val switchRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val homeBtn = if (homeSub == HomeSub.OVERVIEW) makePrimaryButton("Home") { homeSub = HomeSub.OVERVIEW; render() }
        else makeSecondaryButton("Home") { homeSub = HomeSub.OVERVIEW; render() }
        val inboxBtn = if (homeSub == HomeSub.INBOX) makePrimaryButton("Inbox") { homeSub = HomeSub.INBOX; render() }
        else makeSecondaryButton("Inbox") { homeSub = HomeSub.INBOX; render() }
        switchRow.addView(homeBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(6) })
        switchRow.addView(inboxBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        contentContainer.addView(switchRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(10) })

        if (homeSub == HomeSub.OVERVIEW) {
            makeCard {
                val state = engine.deviceStateLabel()
                addView(TextView(this@SenderActivity).apply {
                    text = if (engine.peerJson != null) engine.peerName.ifBlank { "My PC" } else "No paired PC yet"
                    textSize = 18f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    val ipStr = engine.reachableIp?.let { " · $it" } ?: ""
                    val rttStr = engine.reachableRttMs?.let { " · ${it}ms" } ?: ""
                    text = "$state$ipStr$rttStr"
                    textSize = 14f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(10))
                })
                if (engine.peerJson != null) {
                    addView(makeSecondaryButton("Check connection") { engine.probePeer() })
                } else {
                    addView(makePrimaryButton("Pair once under Devices") { tab = MainTab.DEVICES; render() })
                }
            }

            addSectionTitle("Quick actions")
            val row1 = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            row1.addView(makePrimaryButton("Pick & send file") { pickFiles() },
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(6) })
            row1.addView(makePrimaryButton("Send clipboard") { engine.sendClipboardNow() },
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            contentContainer.addView(row1, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) })

            val row2 = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            row2.addView(makeSecondaryButton("Grant phone folder") { tab = MainTab.FILES_SYNC; filesSub = FilesSub.PHONE_FILES; render() },
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(6) })
            row2.addView(makeSecondaryButton("Open full Inbox") { homeSub = HomeSub.INBOX; render() },
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            contentContainer.addView(row2, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(12) })

            addSectionTitle("Recent activity")
            val items = engine.store.listInbox().take(10)
            if (items.isEmpty()) {
                makeCard {
                    addView(TextView(this@SenderActivity).apply {
                        text = "No transfers yet. Send a screenshot or document from PC or Android."
                        setTextColor(Color.parseColor("#94A3B8"))
                    })
                }
            } else {
                items.forEach { renderInboxCard(it) }
            }
        } else {
            addSectionTitle("Inbox")
            val searchEdit = EditText(this).apply {
                hint = "Find files, screenshots, photos, notes, links…"
                setText(inboxSearch)
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                background = cardDrawable(Color.parseColor("#0F172A"))
                setPadding(dp(12), dp(10), dp(12), dp(10))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) {
                        inboxSearch = s?.toString() ?: ""
                        refreshFilteredInbox()
                    }
                })
            }
            contentContainer.addView(searchEdit, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) })

            val chipRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            for (cat in listOf("All", "File", "Screenshot", "Photo", "Note", "Link")) {
                val active = inboxCategory == cat
                val b = Button(this).apply {
                    text = cat
                    isAllCaps = false
                    textSize = 11f
                    setTextColor(Color.WHITE)
                    background = pillDrawable(if (active) Color.parseColor("#2563EB") else Color.parseColor("#334155"))
                    setPadding(dp(8), dp(4), dp(8), dp(4))
                    setOnClickListener {
                        inboxCategory = cat
                        render()
                    }
                }
                chipRow.addView(b, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(4) })
            }
            contentContainer.addView(chipRow, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(10) })

            inboxListHost = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            contentContainer.addView(inboxListHost)
            refreshFilteredInbox()
        }
    }

    private var inboxListHost: LinearLayout? = null

    private fun refreshFilteredInbox() {
        val host = inboxListHost ?: return
        host.removeAllViews()
        val q = inboxSearch.trim().lowercase()
        val filtered = engine.store.listInbox().filter { item ->
            (q.isEmpty() || item.title.lowercase().contains(q) || item.sender.lowercase().contains(q)) &&
                (inboxCategory == "All" || item.category == inboxCategory)
        }
        if (filtered.isEmpty()) {
            host.addView(TextView(this).apply {
                text = "No matching items."
                setTextColor(Color.parseColor("#94A3B8"))
            })
            return
        }
        for (item in filtered) {
            host.addView(buildInboxCardView(item))
        }
    }

    private fun renderInboxCard(item: InboxStore.InboxItem) {
        contentContainer.addView(buildInboxCardView(item))
    }

    private fun buildInboxCardView(item: InboxStore.InboxItem): View {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable()
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val path = item.filePath
        if (path != null && File(path).exists() && item.category in setOf("Screenshot", "Photo")) {
            val opts = BitmapFactory.Options().apply { inSampleSize = 4 }
            val bmp = BitmapFactory.decodeFile(path, opts)
            if (bmp != null) {
                row.addView(ImageView(this).apply {
                    setImageBitmap(bmp)
                    scaleType = ImageView.ScaleType.CENTER_CROP
                }, LinearLayout.LayoutParams(dp(56), dp(56)).apply { rightMargin = dp(10) })
            }
        }
        val textCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        textCol.addView(TextView(this).apply {
            text = item.title
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
        })
        val sizePart = item.sizeBytes?.let { " · ${engine.formatBytes(it)}" } ?: ""
        textCol.addView(TextView(this).apply {
            text = "[${item.category}] [${item.direction}] · ${item.sender} · ${item.arrived}$sizePart"
            textSize = 12f
            setTextColor(Color.parseColor("#94A3B8"))
        })
        row.addView(textCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        card.addView(row)

        val actions = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(8), 0, 0)
        }
        if (path != null && File(path).exists()) {
            actions.addView(makeSecondaryButton("Open") { openLocalFile(path, item.title) },
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
            actions.addView(makeSecondaryButton("Save to Downloads") {
                try {
                    val mime = guessMime(item.title)
                    val msg = engine.store.exportToDownloads(path, item.title, mime)
                    AlertDialog.Builder(this).setMessage(msg).setPositiveButton("OK", null).show()
                } catch (e: Exception) {
                    AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
                }
            })
        } else {
            if (item.category == "Link") {
                actions.addView(makeSecondaryButton("Open link") { openValidatedLink(item.title) },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
            }
            actions.addView(makeSecondaryButton("Copy") {
                copyText(item.title)
            })
        }
        card.addView(actions)
        return card.apply {
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
        }
    }

    private fun renderSend() {
        addSectionTitle("Send to paired PC")

        if (pendingShareUris.isNotEmpty()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "Shared item ready (${pendingShareUris.size})"
                    textSize = 16f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                for (uri in pendingShareUris) {
                    val name = queryUriName(uri)
                    val previewRow = LinearLayout(this@SenderActivity).apply {
                        orientation = LinearLayout.HORIZONTAL
                        gravity = Gravity.CENTER_VERTICAL
                        setPadding(0, dp(6), 0, dp(6))
                    }
                    try {
                        val mime = contentResolver.getType(uri) ?: ""
                        if (mime.startsWith("image/")) {
                            contentResolver.openInputStream(uri)?.use { stream ->
                                val opts = BitmapFactory.Options().apply { inSampleSize = 4 }
                                val bmp = BitmapFactory.decodeStream(stream, null, opts)
                                if (bmp != null) {
                                    previewRow.addView(ImageView(this@SenderActivity).apply {
                                        setImageBitmap(bmp)
                                        scaleType = ImageView.ScaleType.CENTER_CROP
                                    }, LinearLayout.LayoutParams(dp(56), dp(56)).apply { rightMargin = dp(10) })
                                }
                            }
                        }
                    } catch (_: Exception) {
                    }
                    previewRow.addView(TextView(this@SenderActivity).apply {
                        text = name
                        setTextColor(Color.parseColor("#E2E8F0"))
                    })
                    addView(previewRow)
                }
                val btnRow = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                btnRow.addView(makePrimaryButton("Send to ${engine.peerName.ifBlank { "My PC" }}") {
                    val toSend = pendingShareUris
                    pendingShareUris = emptyList()
                    engine.sendFiles(toSend)
                }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                btnRow.addView(makeSecondaryButton("Clear") {
                    pendingShareUris = emptyList()
                    render()
                })
                addView(btnRow)
            }
        }

        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Files, screenshots, and documents"
                textSize = 16f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Preserves original file quality and filenames. Also supports Share → NexRelay from screenshot previews, Gallery, Files, and Chrome."
                textSize = 13f
                setTextColor(Color.parseColor("#94A3B8"))
                setPadding(0, dp(4), 0, dp(10))
            })
            addView(makePrimaryButton("Choose files from device…") { pickFiles() })
        }

        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Send note or link"
                textSize = 16f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            })
            val edit = EditText(this@SenderActivity).apply {
                hint = "Type or paste a link (https://...) or note…"
                setText(noteDraft)
                minLines = 3
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                background = cardDrawable(Color.parseColor("#0F172A"))
                setPadding(dp(10), dp(10), dp(10), dp(10))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) { noteDraft = s?.toString() ?: "" }
                })
            }
            addView(edit, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { topMargin = dp(8); bottomMargin = dp(8) })
            val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
            row.addView(makeSecondaryButton("Paste") {
                val cm = getSystemService(ClipboardManager::class.java)
                val t = cm?.primaryClip?.getItemAt(0)?.coerceToText(this@SenderActivity)?.toString()
                if (!t.isNullOrEmpty()) {
                    noteDraft = t
                    render()
                }
            }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
            row.addView(makePrimaryButton("Send note / link") {
                val text = noteDraft.trim()
                if (text.isNotEmpty()) {
                    noteDraft = ""
                    pendingShareText = null
                    engine.sendTextItem("Text", text)
                }
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(row)
        }

        val recs = synchronized(engine.receipts) { engine.receipts.toList() }
        if (recs.isNotEmpty()) {
            addSectionTitle("Delivery receipts")
            for (r in recs) {
                makeCard {
                    addView(TextView(this@SenderActivity).apply {
                        text = "${if (r.ok) "CONFIRMED" else "FAILED"} · ${r.label}"
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(Color.parseColor(if (r.ok) "#4ADE80" else "#F87171"))
                    })
                    addView(TextView(this@SenderActivity).apply {
                        text = r.detail
                        textSize = 13f
                        setTextColor(Color.parseColor("#CBD5E1"))
                    })
                }
            }
        }
    }

    private fun renderClipboard() {
        addSectionTitle("Clipboard")
        makeCard {
            addView(makePrimaryButton("Send clipboard") { engine.sendClipboardNow() })
            val toggle = Switch(this@SenderActivity).apply {
                text = "Opt-in shared clipboard"
                setTextColor(Color.WHITE)
                isChecked = engine.isSharedClipboardEnabled()
                setPadding(0, dp(12), 0, dp(6))
                setOnCheckedChangeListener { _, checked ->
                    engine.setSharedClipboardEnabled(checked)
                }
            }
            addView(toggle)
            addView(TextView(this@SenderActivity).apply {
                text = "Shared clipboard is opt-in and off by default. Android 10+ restricts background clipboard reads, so automatic clipboard updates apply when NexRelay is in the foreground; tap Send clipboard anytime for instant manual sharing."
                textSize = 12f
                setTextColor(Color.parseColor("#94A3B8"))
            })
        }

        addSectionTitle("Clipboard history")
        val entries = engine.store.listClipboard()
        if (entries.isEmpty()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "No clipboard items sent or received yet."
                    setTextColor(Color.parseColor("#94A3B8"))
                })
            }
        } else {
            for (e in entries) {
                makeCard {
                    addView(TextView(this@SenderActivity).apply {
                        text = e.text
                        setTextColor(Color.WHITE)
                        textSize = 14f
                    })
                    addView(TextView(this@SenderActivity).apply {
                        text = "${e.direction} · ${e.peerName} · ${e.createdAt}"
                        textSize = 12f
                        setTextColor(Color.parseColor("#94A3B8"))
                        setPadding(0, dp(4), 0, dp(8))
                    })
                    val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                    row.addView(makeSecondaryButton("Copy") { copyText(e.text) },
                        LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
                    row.addView(makeSecondaryButton("Send again") { engine.sendTextItem("Clipboard", e.text) })
                    addView(row)
                }
            }
        }
    }

    private fun renderFilesAndSync() {
        val segRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for ((sub, label) in listOf(
            FilesSub.PHONE_FILES to "Phone files",
            FilesSub.FOLDER_SYNC to "Folder sync",
            FilesSub.DOWNLOADS to "Downloads"
        )) {
            val active = filesSub == sub
            val b = if (active) makePrimaryButton(label) { filesSub = sub; render() }
            else makeSecondaryButton(label) { filesSub = sub; render() }
            segRow.addView(b, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(4) })
        }
        contentContainer.addView(segRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(10) })

        when (filesSub) {
            FilesSub.PHONE_FILES -> renderPhoneFilesTab()
            FilesSub.FOLDER_SYNC -> renderFolderSyncTab()
            FilesSub.DOWNLOADS -> renderDownloadsTab()
        }
    }

    private fun renderPhoneFilesTab() {
        addSectionTitle("Phone files")
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Grant your paired PC read access to selected folders only. You can revoke access anytime."
                textSize = 13f
                setTextColor(Color.parseColor("#CBD5E1"))
                setPadding(0, 0, 0, dp(10))
            })
            addView(makePrimaryButton("Grant folder access…") {
                startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
                }, REQ_PICK_TREE)
            })
        }

        val roots = engine.saf.listRoots()
        if (roots.isEmpty()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "No folders granted yet."
                    setTextColor(Color.parseColor("#94A3B8"))
                })
            }
        } else {
            for (r in roots) {
                makeCard {
                    addView(TextView(this@SenderActivity).apply {
                        text = r.name
                        textSize = 16f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(Color.WHITE)
                    })
                    addView(TextView(this@SenderActivity).apply {
                        text = "Accessible to paired PC over local mTLS"
                        textSize = 12f
                        setTextColor(Color.parseColor("#94A3B8"))
                        setPadding(0, dp(2), 0, dp(8))
                    })
                    addView(makeSecondaryButton("Revoke access") {
                        engine.saf.revokeTree(r.id)
                        render()
                    })
                }
            }
        }
    }

    private fun renderFolderSyncTab() {
        addSectionTitle("Folder sync")
        makeCard {
            background = cardDrawable(Color.parseColor("#422006"), Color.parseColor("#F59E0B"))
            addView(TextView(this@SenderActivity).apply {
                text = "UI built with backend pending (M4)"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor("#FDE047"))
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Folder pairs, directions, pause state, and conflict rules save locally. The automated resumable tree-sync engine (M4) is not active yet."
                textSize = 12f
                setTextColor(Color.parseColor("#FEF08A"))
            })
        }

        val roots = engine.saf.listRoots()
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Pair a phone folder with a PC folder"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
                textSize = 16f
            })
            if (roots.isEmpty()) {
                addView(TextView(this@SenderActivity).apply {
                    text = "Grant a folder under Phone files first to pair it here."
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(6), 0, 0)
                })
            } else {
                val rootSpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(this@SenderActivity, android.R.layout.simple_spinner_dropdown_item, roots.map { it.name })
                }
                val pcInput = EditText(this@SenderActivity).apply {
                    hint = "PC folder path (e.g. C:\\Users\\...\\Pictures)"
                    setText(syncPcDraft)
                    setTextColor(Color.WHITE)
                    setHintTextColor(Color.parseColor("#94A3B8"))
                    addTextChangedListener(object : TextWatcher {
                        override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                        override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                        override fun afterTextChanged(s: Editable?) { syncPcDraft = s?.toString() ?: "" }
                    })
                }
                val dirs = listOf("Phone -> PC", "PC -> Phone", "Two-way")
                val dirSpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(this@SenderActivity, android.R.layout.simple_spinner_dropdown_item, dirs)
                }
                val policies = listOf("Keep newer", "Keep phone", "Keep PC", "Keep both")
                val policySpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(this@SenderActivity, android.R.layout.simple_spinner_dropdown_item, policies)
                }
                addView(rootSpinner)
                addView(pcInput)
                addView(dirSpinner)
                addView(policySpinner)
                addView(makePrimaryButton("Save sync pair") {
                    val r = roots.getOrNull(rootSpinner.selectedItemPosition) ?: return@makePrimaryButton
                    val pc = syncPcDraft.trim()
                    if (pc.isNotEmpty()) {
                        engine.store.insertSyncPair(
                            r.id, r.name, pc,
                            dirs[dirSpinner.selectedItemPosition],
                            policies[policySpinner.selectedItemPosition]
                        )
                        syncPcDraft = ""
                        render()
                    }
                })
            }
        }

        for (p in engine.store.listSyncPairs()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "${p.phoneFolderName}  [${p.direction}]  ${p.pcFolder}"
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "Status: ${if (p.paused) "Paused" else "Ready (backend pending)"} · Conflicts: ${p.conflictPolicy}"
                    textSize = 12f
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(4), 0, dp(8))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makeSecondaryButton(if (p.paused) "Resume" else "Pause syncing") {
                    engine.store.setSyncPairPaused(p.id, !p.paused)
                    render()
                }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
                row.addView(makeSecondaryButton("Remove") {
                    engine.store.deleteSyncPair(p.id)
                    render()
                })
                addView(row)
            }
        }
    }

    private fun renderDownloadsTab() {
        addSectionTitle("Downloads")
        makeCard {
            background = cardDrawable(Color.parseColor("#422006"), Color.parseColor("#F59E0B"))
            addView(TextView(this@SenderActivity).apply {
                text = "Handoff works end to end · Managed Range downloader pending"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor("#FDE047"))
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Hand off download URLs and resume metadata to your PC over mTLS. Automated byte-range resumption is pending; opening a handoff launches your browser."
                textSize = 12f
                setTextColor(Color.parseColor("#FEF08A"))
            })
        }

        makeCard {
            val urlEdit = EditText(this@SenderActivity).apply {
                hint = "https://example.com/file.zip"
                setText(dlUrlDraft)
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) { dlUrlDraft = s?.toString() ?: "" }
                })
            }
            val nameEdit = EditText(this@SenderActivity).apply {
                hint = "Filename (optional)"
                setText(dlNameDraft)
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) { dlNameDraft = s?.toString() ?: "" }
                })
            }
            val doneEdit = EditText(this@SenderActivity).apply {
                hint = "Bytes downloaded (default 0)"
                setText(dlDoneDraft)
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) { dlDoneDraft = s?.toString() ?: "0" }
                })
            }
            val totalEdit = EditText(this@SenderActivity).apply {
                hint = "Total bytes (optional)"
                setText(dlTotalDraft)
                setTextColor(Color.WHITE)
                setHintTextColor(Color.parseColor("#94A3B8"))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) { dlTotalDraft = s?.toString() ?: "" }
                })
            }
            val resumeSwitch = Switch(this@SenderActivity).apply {
                text = "Can resume from current position"
                setTextColor(Color.WHITE)
                isChecked = dlResumableDraft
                setOnCheckedChangeListener { _, checked -> dlResumableDraft = checked }
            }
            addView(urlEdit)
            addView(nameEdit)
            addView(doneEdit)
            addView(totalEdit)
            addView(resumeSwitch)
            addView(makePrimaryButton("Hand off to PC") {
                val url = dlUrlDraft.trim()
                if (url.isNotEmpty()) {
                    engine.sendDownloadHandoff(
                        url = url,
                        filename = dlNameDraft.trim().ifEmpty { null },
                        bytesDone = dlDoneDraft.trim().toLongOrNull() ?: 0L,
                        totalBytes = dlTotalDraft.trim().toLongOrNull(),
                        resumable = dlResumableDraft
                    )
                }
            })
        }

        for (d in engine.store.listDownloadHandoffs()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = d.filename ?: d.url
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    val resumeText = if (d.resumable) "Can resume from ${engine.formatBytes(d.bytesDone)}" else "Requires fresh download"
                    text = "${d.direction} · $resumeText · ${d.createdAt}\n${d.url}"
                    textSize = 12f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(8))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makeSecondaryButton("Open link") { openValidatedLink(d.url) },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
                row.addView(makeSecondaryButton("Copy URL") { copyText(d.url) })
                addView(row)
            }
        }
    }

    private fun renderDevices() {
        addSectionTitle("Devices and connectivity")
        val netInfo = NetworkStatus.inspect(this)

        if (engine.peerJson != null) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = engine.peerName.ifBlank { "My PC" }
                    textSize = 18f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    val ipStr = engine.reachableIp?.let { "\nLast verified IP: $it:46272" } ?: ""
                    val rttStr = engine.reachableRttMs?.let { " (${it}ms)" } ?: ""
                    val errStr = if (engine.probeError.isNotBlank()) "\nLast check: ${engine.probeError}" else ""
                    text = "${engine.deviceStateLabel()}\nFingerprint: ${engine.peerFingerprint}$ipStr$rttStr$errStr"
                    textSize = 13f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(10))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makePrimaryButton("Check connection") { engine.probePeer() },
                    LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                row.addView(makeSecondaryButton("Forget device") {
                    AlertDialog.Builder(this@SenderActivity)
                        .setMessage("Forget ${engine.peerName.ifBlank { "My PC" }}?")
                        .setNegativeButton("Cancel", null)
                        .setPositiveButton("Forget") { _, _ -> engine.forgetDevice() }
                        .show()
                })
                addView(row)
            }

            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "Hotspot / LAN IPv4 fallback"
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "Optional: if your hotspot blocks mDNS multicast, enter your PC's local IPv4 address."
                    textSize = 12f
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(2), 0, dp(6))
                })
                val ipEdit = EditText(this@SenderActivity).apply {
                    hint = "Auto (mDNS + last seen)"
                    setText(manualIpDraft)
                    setTextColor(Color.WHITE)
                    setHintTextColor(Color.parseColor("#94A3B8"))
                    addTextChangedListener(object : TextWatcher {
                        override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                        override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                        override fun afterTextChanged(s: Editable?) { manualIpDraft = s?.toString() ?: "" }
                    })
                }
                addView(ipEdit)
                addView(makeSecondaryButton("Save & probe") {
                    engine.setManualPeerIp(manualIpDraft)
                    engine.probePeer()
                })
            }
        } else {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "Pair once with your Windows PC"
                    textSize = 17f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "On Windows, open Devices → Add device → Show pairing QR, then scan it here."
                    textSize = 13f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(10))
                })
                addView(makePrimaryButton("Add device (Scan pairing QR)") {
                    val options = ScanOptions()
                        .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                        .setPrompt("Scan Add device QR on Windows")
                        .setBeepEnabled(false)
                    startActivityForResult(options.createScanIntent(this@SenderActivity), REQ_SCAN_QR)
                })
            }
        }

        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "This phone's local addresses"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            })
            addView(TextView(this@SenderActivity).apply {
                text = if (netInfo.ipv4Addresses.isEmpty()) {
                    "No active local IPv4 interface detected."
                } else {
                    netInfo.ipv4Addresses.joinToString("\n")
                }
                textSize = 13f
                setTextColor(Color.parseColor("#CBD5E1"))
                setPadding(0, dp(4), 0, 0)
            })
        }

        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Remote connectivity (different networks)"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Remote · Not configured (local-only offline mode)"
                setTextColor(Color.parseColor("#94A3B8"))
                setPadding(0, dp(4), 0, dp(4))
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Local transfers stay offline and cloud-free over hotspot or local Wi-Fi. Remote connectivity for separate networks is a planned mode."
                textSize = 12f
                setTextColor(Color.parseColor("#94A3B8"))
            })
        }
    }

    private fun pickFiles() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        startActivityForResult(intent, REQ_PICK_FILES)
    }

    @Deprecated("Activity result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (resultCode != RESULT_OK || data == null) return
        when (requestCode) {
            REQ_SCAN_QR -> {
                val qr = data.getStringExtra("SCAN_RESULT") ?: return
                if (!qr.startsWith(PAIR_PREFIX)) {
                    AlertDialog.Builder(this)
                        .setMessage("Open Devices → Add device on Windows and scan its pairing QR.")
                        .setPositiveButton("OK", null).show()
                    return
                }
                AlertDialog.Builder(this)
                    .setMessage("Pair with the PC showing this QR?")
                    .setNegativeButton("Cancel", null)
                    .setPositiveButton("Pair") { _, _ ->
                        engine.pairWithInvitation(qr.removePrefix(PAIR_PREFIX)) { res ->
                            res.onFailure {
                                AlertDialog.Builder(this)
                                    .setMessage(it.message ?: "Pairing failed.")
                                    .setPositiveButton("OK", null).show()
                            }
                        }
                    }.show()
            }
            REQ_PICK_FILES -> {
                val uris = mutableListOf<Uri>()
                val clip = data.clipData
                if (clip != null) {
                    for (i in 0 until clip.itemCount) {
                        clip.getItemAt(i).uri?.let { uris.add(it) }
                    }
                } else {
                    data.data?.let { uris.add(it) }
                }
                if (uris.isNotEmpty()) {
                    engine.sendFiles(uris)
                }
            }
            REQ_PICK_TREE -> {
                val uri = data.data ?: return
                try {
                    engine.saf.grantTree(uri)
                    render()
                } catch (e: Exception) {
                    AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
                }
            }
        }
    }

    private fun queryUriName(uri: Uri): String {
        return contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            ?: "Selected file"
    }

    private fun copyText(text: String) {
        val cm = getSystemService(ClipboardManager::class.java)
        cm?.setPrimaryClip(ClipData.newPlainText("NexRelay", text))
        AlertDialog.Builder(this).setMessage("Copied to clipboard.").setPositiveButton("OK", null).show()
    }

    private fun guessMime(filename: String): String {
        val ext = filename.substringAfterLast('.', "").lowercase()
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
    }

    private fun openLocalFile(path: String, displayName: String) {
        try {
            val uri = FileProvider.getUriForFile(this, "dev.nexrelay.sender.fileprovider", File(path))
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, guessMime(displayName))
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(intent, "Open $displayName"))
        } catch (e: ActivityNotFoundException) {
            AlertDialog.Builder(this).setMessage("No app available to open $displayName.").setPositiveButton("OK", null).show()
        } catch (e: Exception) {
            AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
        }
    }

    private fun openValidatedLink(url: String) {
        val trimmed = url.trim()
        val lower = trimmed.lowercase()
        if (!(lower.startsWith("http://") || lower.startsWith("https://"))) {
            AlertDialog.Builder(this).setMessage("Only http:// or https:// links can be opened.").setPositiveButton("OK", null).show()
            return
        }
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(trimmed)))
        } catch (e: Exception) {
            AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
        }
    }
}
