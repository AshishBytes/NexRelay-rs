package dev.nexrelay.sender

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.text.Editable
import android.text.TextUtils
import android.text.TextWatcher
import android.util.LruCache
import android.view.Gravity
import android.view.View
import android.webkit.MimeTypeMap
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.HorizontalScrollView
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
        private val TIMELINE_CATEGORIES = listOf("All", "File", "Screenshot", "Photo", "Link", "Note", "Clipboard")
    }

    private enum class MainTab { WORKSPACE, CLIPBOARD, FILES_SYNC, DEVICES }
    private enum class FilesSub { PHONE_FILES, FOLDER_SYNC, DOWNLOADS }

    private lateinit var engine: RelayEngine
    private var tab = MainTab.WORKSPACE
    private var filesSub = FilesSub.PHONE_FILES

    private lateinit var headerStatusPill: TextView
    private lateinit var errorBannerCard: LinearLayout
    private lateinit var errorBannerText: TextView
    private lateinit var activeTransferCard: LinearLayout
    private lateinit var activeTransferText: TextView
    private lateinit var activeTransferBar: ProgressBar
    private lateinit var activeCancelBtn: Button
    private lateinit var contentScroll: ScrollView
    private lateinit var contentContainer: LinearLayout
    private val navButtons = mutableMapOf<MainTab, Button>()

    // Shared UI state
    private var pendingShareUris: List<Uri> = emptyList()
    private var pendingShareText: String? = null
    private var inboxSearch: String = ""
    private var inboxCategory: String = "All"
    private var noteDraft: String = ""
    private var dlUrlDraft: String = ""
    private var dlNameDraft: String = ""
    private var manualIpDraft: String = ""
    private var connectionDetailsExpanded: Boolean = false

    // Incremental workspace refresh state so background events do not reset EditText focus/cursor
    private var renderedTab: MainTab? = null
    private var renderedWorkspaceSig: String? = null
    private var forceRebuild: Boolean = true
    private var timelineListHost: LinearLayout? = null
    private var workspaceComposerEdit: EditText? = null

    private val thumbCache = LruCache<String, Bitmap>(40)
    private val observer: () -> Unit = { render() }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun peerDisplayName(): String = engine.peerName.ifBlank { "My PC" }

    private fun cardDrawable(
        bg: Int = Color.parseColor("#1E293B"),
        stroke: Int = Color.parseColor("#334155"),
        radiusDp: Int = 12
    ): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            setStroke(dp(1), stroke)
            cornerRadius = dp(radiusDp).toFloat()
        }
    }

    private fun pillDrawable(bg: Int, radiusDp: Int = 20): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            cornerRadius = dp(radiusDp).toFloat()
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

        // Top Header with connection status pill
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
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setOnClickListener {
                switchTab(MainTab.DEVICES)
            }
        }
        header.addView(headerStatusPill)
        root.addView(header)

        // Dismissible error notice only (never a sticky green status banner)
        errorBannerCard = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(Color.parseColor("#7F1D1D"), Color.parseColor("#EF4444"), 10)
            setPadding(dp(12), dp(8), dp(10), dp(8))
            visibility = View.GONE
        }
        errorBannerText = TextView(this).apply {
            textSize = 13f
            setTextColor(Color.parseColor("#FECACA"))
        }
        val dismissErrorBtn = Button(this).apply {
            text = "Dismiss"
            isAllCaps = false
            textSize = 12f
            setTextColor(Color.WHITE)
            background = pillDrawable(Color.parseColor("#991B1B"), 8)
            minHeight = dp(34)
            setPadding(dp(10), dp(4), dp(10), dp(4))
            setOnClickListener { engine.clearError() }
        }
        errorBannerCard.addView(errorBannerText, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        errorBannerCard.addView(dismissErrorBtn)
        root.addView(errorBannerCard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { setMargins(dp(14), dp(2), dp(14), dp(4)) })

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
            isAllCaps = false
            textSize = 12f
            setTextColor(Color.WHITE)
            background = pillDrawable(Color.parseColor("#1E40AF"), 8)
            minHeight = dp(36)
            setPadding(dp(10), dp(4), dp(10), dp(4))
            setOnClickListener { engine.cancelActiveTransfer() }
        }
        activeRow.addView(activeTransferText, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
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

        // Bottom Navigation Bar (4 touch-friendly primary tabs)
        val bottomNav = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(Color.parseColor("#1E293B"))
            setPadding(dp(6), dp(6), dp(6), dp(10))
        }
        val tabs = listOf(
            MainTab.WORKSPACE to "My PC",
            MainTab.CLIPBOARD to "Clipboard",
            MainTab.FILES_SYNC to "Files & Sync",
            MainTab.DEVICES to "Devices"
        )
        for ((t, label) in tabs) {
            val btn = Button(this).apply {
                text = label
                textSize = 12f
                isAllCaps = false
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                minHeight = dp(48)
                setPadding(dp(6), dp(8), dp(6), dp(8))
                setOnClickListener { switchTab(t) }
            }
            navButtons[t] = btn
            bottomNav.addView(btn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                rightMargin = if (t != MainTab.DEVICES) dp(4) else 0
            })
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
        forceRebuild = true
        render()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        engine.setWindowFocused(hasFocus)
    }

    private fun switchTab(target: MainTab) {
        if (tab != target) {
            tab = target
            engine.clearError()
            forceRebuild = true
            render()
        } else {
            forceRebuild = true
            render()
        }
    }

    private fun handleIncomingIntent(intent: Intent?) {
        intent ?: return
        when (intent.action) {
            Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                val streamUri = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                val fallbackUri = streamUri ?: extractClipDataUris(intent.clipData).firstOrNull()
                val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
                if (fallbackUri != null) {
                    pendingShareUris = listOf(fallbackUri)
                    pendingShareText = null
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                } else if (!text.isNullOrBlank()) {
                    pendingShareText = text
                    noteDraft = text
                    pendingShareUris = emptyList()
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                }
                if (engine.peerJson != null) engine.probePeer()
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                val streamUris = intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM) ?: arrayListOf()
                val uris = if (streamUris.isNotEmpty()) streamUris else extractClipDataUris(intent.clipData)
                if (uris.isNotEmpty()) {
                    pendingShareUris = uris
                    pendingShareText = null
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                    if (engine.peerJson != null) engine.probePeer()
                }
            }
        }
    }

    private fun extractClipDataUris(clip: ClipData?): List<Uri> {
        if (clip == null) return emptyList()
        val out = mutableListOf<Uri>()
        for (i in 0 until clip.itemCount) {
            clip.getItemAt(i).uri?.let { out.add(it) }
        }
        return out
    }

    private fun currentWorkspaceSignature(): String {
        return "${engine.peerJson != null}|${peerDisplayName()}|${pendingShareUris.size}|${pendingShareText != null}|$inboxCategory"
    }

    private fun render() {
        val state = engine.deviceStateLabel()
        val peerLabel = if (engine.peerJson != null) peerDisplayName() else "No device"
        headerStatusPill.text = "$peerLabel · $state"
        val pillColor = when {
            state.startsWith("Reachable") -> Color.parseColor("#15803D")
            state.startsWith("Listening") -> Color.parseColor("#B45309")
            else -> Color.parseColor("#334155")
        }
        headerStatusPill.background = pillDrawable(pillColor)

        navButtons[MainTab.WORKSPACE]?.text = if (engine.peerJson != null) peerDisplayName() else "My PC"

        val err = engine.errorMessage
        if (err.isNotBlank()) {
            errorBannerText.text = err
            errorBannerCard.visibility = View.VISIBLE
        } else {
            errorBannerCard.visibility = View.GONE
        }

        if (engine.activeTransferId != 0L) {
            activeTransferCard.visibility = View.VISIBLE
            val pct = if (engine.activeTotal > 0L) {
                ((engine.activeTransferred * 100L) / engine.activeTotal).toInt().coerceIn(0, 100)
            } else 0
            activeTransferText.text = if (engine.activeTotal > 0L) {
                "${engine.activeTransferLabel} (${engine.formatBytes(engine.activeTransferred)} / ${engine.formatBytes(engine.activeTotal)})"
            } else {
                engine.activeTransferLabel
            }
            activeTransferBar.isIndeterminate = engine.activeTotal <= 0L
            activeTransferBar.progress = pct
        } else {
            activeTransferCard.visibility = View.GONE
        }

        for ((t, btn) in navButtons) {
            val active = (t == tab)
            btn.background = pillDrawable(if (active) Color.parseColor("#2563EB") else Color.TRANSPARENT, 10)
            btn.setTextColor(if (active) Color.WHITE else Color.parseColor("#94A3B8"))
        }

        val sig = currentWorkspaceSignature()
        if (!forceRebuild && tab == MainTab.WORKSPACE && renderedTab == MainTab.WORKSPACE &&
            renderedWorkspaceSig == sig && timelineListHost != null
        ) {
            refreshTimeline()
            return
        }

        forceRebuild = false
        renderedTab = tab
        renderedWorkspaceSig = if (tab == MainTab.WORKSPACE) sig else null
        timelineListHost = null
        workspaceComposerEdit = null

        contentContainer.removeAllViews()
        when (tab) {
            MainTab.WORKSPACE -> renderWorkspace()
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
            background = pillDrawable(Color.parseColor("#2563EB"), 10)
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

    private fun makeBadge(label: String, bgHex: String, fgHex: String): TextView {
        return TextView(this).apply {
            text = label
            textSize = 11f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.parseColor(fgHex))
            background = pillDrawable(Color.parseColor(bgHex), 8)
            setPadding(dp(8), dp(3), dp(8), dp(3))
        }
    }

    private fun makeStyledInput(
        hintText: String,
        initialText: String,
        minLinesCount: Int = 1,
        onChanged: (String) -> Unit
    ): EditText {
        return EditText(this).apply {
            hint = hintText
            setText(initialText)
            minLines = minLinesCount
            setTextColor(Color.WHITE)
            setHintTextColor(Color.parseColor("#94A3B8"))
            background = cardDrawable(Color.parseColor("#0F172A"), Color.parseColor("#334155"), 10)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) { onChanged(s?.toString() ?: "") }
            })
        }
    }

    private fun renderWorkspace() {
        val peerName = peerDisplayName()
        addSectionTitle(peerName)

        if (engine.peerJson == null) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "No PC paired yet"
                    textSize = 16f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "Pair once under Devices to send files, screenshots, links, and clipboard items over local Wi-Fi or hotspot."
                    textSize = 13f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(10))
                })
                addView(makePrimaryButton("Pair a device") { switchTab(MainTab.DEVICES) })
            }
        }

        if (pendingShareUris.isNotEmpty()) {
            makeCard {
                background = cardDrawable(Color.parseColor("#172554"), Color.parseColor("#3B82F6"), 12)
                addView(TextView(this@SenderActivity).apply {
                    text = "Ready to send (${pendingShareUris.size})"
                    textSize = 16f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                for (uri in pendingShareUris) {
                    val (name, sizeBytes) = queryUriNameAndSize(uri)
                    val previewRow = LinearLayout(this@SenderActivity).apply {
                        orientation = LinearLayout.HORIZONTAL
                        gravity = Gravity.CENTER_VERTICAL
                        setPadding(0, dp(8), 0, dp(8))
                    }
                    val bmp = decodePreviewBitmap(uri, name)
                    if (bmp != null) {
                        previewRow.addView(ImageView(this@SenderActivity).apply {
                            setImageBitmap(bmp)
                            scaleType = ImageView.ScaleType.CENTER_CROP
                        }, LinearLayout.LayoutParams(dp(72), dp(72)).apply { rightMargin = dp(10) })
                    }
                    val infoCol = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.VERTICAL }
                    infoCol.addView(TextView(this@SenderActivity).apply {
                        text = name
                        textSize = 14f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(Color.WHITE)
                    })
                    if (sizeBytes != null) {
                        infoCol.addView(TextView(this@SenderActivity).apply {
                            text = engine.formatBytes(sizeBytes)
                            textSize = 12f
                            setTextColor(Color.parseColor("#BFDBFE"))
                        })
                    }
                    previewRow.addView(infoCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                    addView(previewRow)
                }
                val btnRow = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                btnRow.addView(makePrimaryButton("Send to $peerName") {
                    if (engine.peerJson == null) {
                        engine.sendFiles(pendingShareUris)
                        return@makePrimaryButton
                    }
                    val toSend = pendingShareUris
                    pendingShareUris = emptyList()
                    forceRebuild = true
                    engine.sendFiles(toSend)
                }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                btnRow.addView(makeSecondaryButton("Clear") {
                    pendingShareUris = emptyList()
                    forceRebuild = true
                    render()
                })
                addView(btnRow)
            }
        }

        // Unified attachments + note/link composer directly on "My PC"
        makeCard {
            if (pendingShareText != null) {
                val stagedRow = LinearLayout(this@SenderActivity).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(0, 0, 0, dp(6))
                }
                stagedRow.addView(makeBadge("Shared text/link ready to send", "#1E3A8A", "#BFDBFE"))
                stagedRow.addView(View(this@SenderActivity), LinearLayout.LayoutParams(0, 0, 1f))
                stagedRow.addView(makeSecondaryButton("Clear") {
                    pendingShareText = null
                    noteDraft = ""
                    forceRebuild = true
                    render()
                })
                addView(stagedRow)
            }

            val edit = makeStyledInput(
                hintText = "Write a note or paste a link (https://...)…",
                initialText = noteDraft,
                minLinesCount = 2
            ) { noteDraft = it }
            workspaceComposerEdit = edit
            addView(edit, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) })

            val actionRow = LinearLayout(this@SenderActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            actionRow.addView(makeSecondaryButton("Attach files") { pickFiles() },
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    rightMargin = dp(6)
                })
            actionRow.addView(makeSecondaryButton("Paste") {
                val cm = getSystemService(ClipboardManager::class.java)
                val t = cm?.primaryClip?.getItemAt(0)?.coerceToText(this@SenderActivity)?.toString()
                if (!t.isNullOrEmpty()) {
                    noteDraft = t
                    workspaceComposerEdit?.setText(t)
                    workspaceComposerEdit?.setSelection(t.length)
                }
            }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(6)
            })
            actionRow.addView(makePrimaryButton("Send") {
                val text = noteDraft.trim()
                if (text.isNotEmpty()) {
                    if (engine.peerJson == null) {
                        engine.sendTextItem("Text", text)
                        return@makePrimaryButton
                    }
                    noteDraft = ""
                    pendingShareText = null
                    workspaceComposerEdit?.setText("")
                    forceRebuild = true
                    engine.sendTextItem("Text", text)
                }
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(actionRow)
        }

        // Searchable, filterable timeline
        addSectionTitle("Timeline")
        val searchEdit = makeStyledInput(
            hintText = "Search files, screenshots, links, notes, clipboard…",
            initialText = inboxSearch,
            minLinesCount = 1
        ) {
            inboxSearch = it
            refreshTimeline()
        }
        contentContainer.addView(searchEdit, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(8) })

        val chipScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
        }
        val chipRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (cat in TIMELINE_CATEGORIES) {
            val active = inboxCategory == cat
            val chipBtn = Button(this).apply {
                text = cat
                isAllCaps = false
                textSize = 12f
                minHeight = dp(38)
                minWidth = 0
                setTextColor(Color.WHITE)
                background = pillDrawable(if (active) Color.parseColor("#2563EB") else Color.parseColor("#334155"), 18)
                setPadding(dp(14), dp(6), dp(14), dp(6))
                setOnClickListener {
                    inboxCategory = cat
                    forceRebuild = true
                    render()
                }
            }
            chipRow.addView(chipBtn, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { rightMargin = dp(6) })
        }
        chipScroll.addView(chipRow)
        contentContainer.addView(chipScroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(10) })

        timelineListHost = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        contentContainer.addView(timelineListHost)
        refreshTimeline()
    }

    private fun refreshTimeline() {
        val host = timelineListHost ?: return
        host.removeAllViews()
        val q = inboxSearch.trim().lowercase()
        val allItems = engine.store.listInbox()
        val filtered = allItems.filter { item ->
            val peer = item.sender.ifBlank { peerDisplayName() }
            val dirText = if (item.direction == "sent") "to $peer" else "from $peer"
            val matchesQuery = q.isEmpty() ||
                item.title.lowercase().contains(q) ||
                item.sender.lowercase().contains(q) ||
                item.category.lowercase().contains(q) ||
                dirText.lowercase().contains(q)
            val matchesCat = (inboxCategory == "All" || item.category == inboxCategory)
            matchesQuery && matchesCat
        }
        if (filtered.isEmpty()) {
            host.addView(LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = cardDrawable()
                setPadding(dp(14), dp(12), dp(14), dp(12))
                addView(TextView(this@SenderActivity).apply {
                    text = if (allItems.isEmpty()) {
                        "No activity yet. Attach a file, write a note, or share from another app."
                    } else {
                        "No matching items."
                    }
                    setTextColor(Color.parseColor("#94A3B8"))
                })
            })
            return
        }
        for (item in filtered) {
            host.addView(buildTimelineCardView(item))
        }
    }

    private fun loadCachedThumbnail(path: String): Bitmap? {
        thumbCache.get(path)?.let { return it }
        val file = File(path)
        if (!file.exists()) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
        val sample = if (maxDim > 192) (maxDim / 128).coerceAtLeast(1) else 1
        val bmp = BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample })
        if (bmp != null) thumbCache.put(path, bmp)
        return bmp
    }

    private fun buildTimelineCardView(item: InboxStore.InboxItem): View {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable()
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }

        val localPath = item.filePath?.takeIf { File(it).exists() }
        val thumbPath = localPath ?: engine.store.thumbFileFor(item.id).takeIf { it.exists() }?.absolutePath
        if (thumbPath != null && item.category in setOf("Screenshot", "Photo")) {
            val bmp = loadCachedThumbnail(thumbPath)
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
            maxLines = 3
            ellipsize = TextUtils.TruncateAt.END
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
        })

        // Badges row: Direction + Category + Delivery Status
        val peer = item.sender.ifBlank { peerDisplayName() }
        val dirLabel = if (item.direction == "sent") "To $peer" else "From $peer"
        val (dirBg, dirFg) = if (item.direction == "sent") "#1E3A8A" to "#BFDBFE" else "#134E4A" to "#99F6E4"

        val (statusLabel, statusBg, statusFg) = when (item.receipt) {
            "sending" -> Triple("Sending", "#78350F", "#FDE68A")
            "failed" -> Triple("Failed", "#7F1D1D", "#FCA5A5")
            else -> Triple("Delivered", "#14532D", "#86EFAC")
        }

        val badgeRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(5), 0, dp(3))
        }
        badgeRow.addView(makeBadge(dirLabel, dirBg, dirFg),
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(6)
            })
        badgeRow.addView(makeBadge(item.category, "#334155", "#E2E8F0"),
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(6)
            })
        badgeRow.addView(makeBadge(statusLabel, statusBg, statusFg))
        textCol.addView(badgeRow)

        val sizePart = item.sizeBytes?.let { " · ${engine.formatBytes(it)}" } ?: ""
        textCol.addView(TextView(this).apply {
            text = "${item.arrived}$sizePart"
            textSize = 12f
            setTextColor(Color.parseColor("#94A3B8"))
        })

        if (item.receipt == "failed" && !item.statusDetail.isNullOrBlank()) {
            textCol.addView(TextView(this).apply {
                text = item.statusDetail
                textSize = 12f
                setTextColor(Color.parseColor("#FCA5A5"))
                setPadding(0, dp(2), 0, 0)
            })
        }

        row.addView(textCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        card.addView(row)

        val actions = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(8), 0, 0)
        }
        if (localPath != null) {
            actions.addView(makeSecondaryButton("Open") { openLocalFile(localPath, item.title) },
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    rightMargin = dp(8)
                })
            actions.addView(makeSecondaryButton("Save to Downloads") {
                try {
                    val mime = guessMime(item.title)
                    val msg = engine.store.exportToDownloads(localPath, item.title, mime)
                    AlertDialog.Builder(this).setMessage(msg).setPositiveButton("OK", null).show()
                } catch (e: Exception) {
                    AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
                }
            })
        } else if (item.kind != "file") {
            if (item.category == "Link" || isHttpUrl(item.title)) {
                actions.addView(makeSecondaryButton("Open link") { openValidatedLink(item.title) },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                        rightMargin = dp(8)
                    })
            }
            actions.addView(makeSecondaryButton("Copy") { copyText(item.title) })
        }

        if (actions.childCount > 0) {
            card.addView(actions)
        }

        return card.apply {
            layoutParams = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) }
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
                    val peer = e.peerName.ifBlank { peerDisplayName() }
                    val dirText = if (e.direction == "sent") "To $peer" else "From $peer"
                    addView(TextView(this@SenderActivity).apply {
                        text = "$dirText · ${e.createdAt}"
                        textSize = 12f
                        setTextColor(Color.parseColor("#94A3B8"))
                        setPadding(0, dp(4), 0, dp(8))
                    })
                    val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                    row.addView(makeSecondaryButton("Copy") { copyText(e.text) },
                        LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                            rightMargin = dp(8)
                        })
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
            val b = if (active) makePrimaryButton(label) { filesSub = sub; forceRebuild = true; render() }
            else makeSecondaryButton(label) { filesSub = sub; forceRebuild = true; render() }
            b.textSize = 12f
            b.maxLines = 1
            b.ellipsize = TextUtils.TruncateAt.END
            segRow.addView(b, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                rightMargin = if (sub != FilesSub.DOWNLOADS) dp(6) else 0
            })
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
                        forceRebuild = true
                        render()
                    })
                }
            }
        }
    }

    private fun renderFolderSyncTab() {
        addSectionTitle("Folder sync")
        makeCard {
            background = cardDrawable(Color.parseColor("#1E293B"), Color.parseColor("#3B82F6"))
            addView(TextView(this@SenderActivity).apply {
                text = "Automatic sync is coming"
                textSize = 15f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Select a granted phone folder, sync direction, and conflict rule to save your preferences here. The matching PC folder is chosen in NexRelay on Windows."
                textSize = 13f
                setTextColor(Color.parseColor("#CBD5E1"))
                setPadding(0, dp(4), 0, 0)
            })
        }

        val roots = engine.saf.listRoots()
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Phone folder sync preferences"
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
                textSize = 16f
            })
            if (roots.isEmpty()) {
                addView(TextView(this@SenderActivity).apply {
                    text = "Grant a folder under Phone files first to select it here."
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(6), 0, dp(10))
                })
                addView(makeSecondaryButton("Go to Phone files") {
                    filesSub = FilesSub.PHONE_FILES
                    forceRebuild = true
                    render()
                })
            } else {
                fun addFieldLabel(label: String) {
                    addView(TextView(this@SenderActivity).apply {
                        text = label
                        textSize = 12f
                        setTextColor(Color.parseColor("#94A3B8"))
                        setPadding(0, dp(8), 0, dp(2))
                    })
                }

                addFieldLabel("Phone folder")
                val rootSpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(
                        this@SenderActivity,
                        android.R.layout.simple_spinner_dropdown_item,
                        roots.map { it.name }
                    )
                }
                addView(rootSpinner)

                addFieldLabel("Direction")
                val dirs = listOf("Phone -> PC", "PC -> Phone", "Two-way")
                val dirSpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(this@SenderActivity, android.R.layout.simple_spinner_dropdown_item, dirs)
                }
                addView(dirSpinner)

                addFieldLabel("Conflict rule")
                val policies = listOf("Keep newer", "Keep phone", "Keep PC", "Keep both")
                val policySpinner = Spinner(this@SenderActivity).apply {
                    adapter = ArrayAdapter(this@SenderActivity, android.R.layout.simple_spinner_dropdown_item, policies)
                }
                addView(policySpinner)

                addView(TextView(this@SenderActivity).apply {
                    text = "The paired PC folder is chosen in NexRelay on Windows."
                    textSize = 12f
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(8), 0, dp(10))
                })

                addView(makePrimaryButton("Save sync preference") {
                    val r = roots.getOrNull(rootSpinner.selectedItemPosition) ?: return@makePrimaryButton
                    engine.store.insertSyncPair(
                        r.id,
                        r.name,
                        "Chosen on Windows PC",
                        dirs[dirSpinner.selectedItemPosition],
                        policies[policySpinner.selectedItemPosition]
                    )
                    forceRebuild = true
                    render()
                })
            }
        }

        for (p in engine.store.listSyncPairs()) {
            makeCard {
                val pcNote = if (p.pcFolder.isBlank() || p.pcFolder == "Chosen on Windows PC") {
                    "PC folder chosen on Windows"
                } else {
                    p.pcFolder
                }
                addView(TextView(this@SenderActivity).apply {
                    text = "${p.phoneFolderName}  ·  ${p.direction}"
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    val statusText = if (p.paused) "Paused" else "Saved · Automatic sync is coming"
                    text = "$pcNote\nStatus: $statusText · Conflicts: ${p.conflictPolicy}"
                    textSize = 12f
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, dp(4), 0, dp(8))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makeSecondaryButton(if (p.paused) "Resume" else "Pause syncing") {
                    engine.store.setSyncPairPaused(p.id, !p.paused)
                    forceRebuild = true
                    render()
                }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    rightMargin = dp(8)
                })
                row.addView(makeSecondaryButton("Remove") {
                    engine.store.deleteSyncPair(p.id)
                    forceRebuild = true
                    render()
                })
                addView(row)
            }
        }
    }

    private fun renderDownloadsTab() {
        addSectionTitle("Downloads")
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Send a download link to your paired PC, or open download links received from your PC in your browser."
                textSize = 13f
                setTextColor(Color.parseColor("#CBD5E1"))
            })
        }

        makeCard {
            val urlEdit = makeStyledInput(
                hintText = "https://example.com/file.zip",
                initialText = dlUrlDraft,
                minLinesCount = 1
            ) { dlUrlDraft = it }
            val nameEdit = makeStyledInput(
                hintText = "Filename (optional)",
                initialText = dlNameDraft,
                minLinesCount = 1
            ) { dlNameDraft = it }

            addView(urlEdit, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(8) })
            addView(nameEdit, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = dp(10) })

            val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
            row.addView(makeSecondaryButton("Paste") {
                val cm = getSystemService(ClipboardManager::class.java)
                val t = cm?.primaryClip?.getItemAt(0)?.coerceToText(this@SenderActivity)?.toString()
                if (!t.isNullOrEmpty()) {
                    dlUrlDraft = t
                    forceRebuild = true
                    render()
                }
            }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(8)
            })
            row.addView(makePrimaryButton("Send download link") {
                val url = dlUrlDraft.trim()
                if (url.isNotEmpty()) {
                    val filename = dlNameDraft.trim().ifEmpty { null }
                    if (engine.peerJson == null) {
                        engine.sendDownloadHandoff(
                            url = url,
                            filename = filename,
                            bytesDone = 0L,
                            totalBytes = null,
                            resumable = false
                        )
                        return@makePrimaryButton
                    }
                    dlUrlDraft = ""
                    dlNameDraft = ""
                    forceRebuild = true
                    engine.sendDownloadHandoff(
                        url = url,
                        filename = filename,
                        bytesDone = 0L,
                        totalBytes = null,
                        resumable = false
                    )
                }
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(row)
        }

        for (d in engine.store.listDownloadHandoffs()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = d.filename ?: d.url
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                val peer = peerDisplayName()
                val dirLabel = if (d.direction == "sent") "To $peer" else "From $peer"
                addView(TextView(this@SenderActivity).apply {
                    text = "$dirLabel · ${d.createdAt}\n${d.url}"
                    textSize = 12f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(8))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makeSecondaryButton("Open link") { openValidatedLink(d.url) },
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                        rightMargin = dp(8)
                    })
                row.addView(makeSecondaryButton("Copy URL") { copyText(d.url) })
                addView(row)
            }
        }
    }

    private fun renderDevices() {
        addSectionTitle("Devices")
        val netInfo = NetworkStatus.inspect(this)

        if (engine.peerJson != null) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = peerDisplayName()
                    textSize = 18f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = engine.deviceStateLabel()
                    textSize = 14f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, dp(4), 0, dp(10))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makePrimaryButton("Check connection") { engine.probePeer() },
                    LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                        rightMargin = dp(8)
                    })
                row.addView(makeSecondaryButton("Forget device") {
                    AlertDialog.Builder(this@SenderActivity)
                        .setMessage("Forget ${peerDisplayName()}?")
                        .setNegativeButton("Cancel", null)
                        .setPositiveButton("Forget") { _, _ -> engine.forgetDevice() }
                        .show()
                })
                addView(row)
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

        // Expandable Connection details section (IP addresses, RTT, fingerprint, manual IPv4 fallback)
        makeCard {
            val toggleHeader = LinearLayout(this@SenderActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setOnClickListener {
                    connectionDetailsExpanded = !connectionDetailsExpanded
                    forceRebuild = true
                    render()
                }
            }
            toggleHeader.addView(TextView(this@SenderActivity).apply {
                text = "Connection details"
                textSize = 16f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.WHITE)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            toggleHeader.addView(makeSecondaryButton(if (connectionDetailsExpanded) "Hide" else "Show") {
                connectionDetailsExpanded = !connectionDetailsExpanded
                forceRebuild = true
                render()
            })
            addView(toggleHeader)

            if (connectionDetailsExpanded) {
                if (engine.peerJson != null) {
                    val ipStr = engine.reachableIp?.let { "$it:46272" } ?: "Not verified yet"
                    val rttStr = engine.reachableRttMs?.let { "${it} ms" } ?: "—"
                    val errStr = if (engine.probeError.isNotBlank()) "\nLast check: ${engine.probeError}" else ""
                    addView(TextView(this@SenderActivity).apply {
                        text = "Peer IP: $ipStr\nLatency (RTT): $rttStr\nCertificate fingerprint:\n${engine.peerFingerprint}$errStr"
                        textSize = 13f
                        setTextColor(Color.parseColor("#CBD5E1"))
                        setPadding(0, dp(10), 0, dp(10))
                    })
                }

                addView(TextView(this@SenderActivity).apply {
                    text = "This phone's local IPv4 addresses"
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(Color.WHITE)
                    setPadding(0, dp(4), 0, dp(2))
                })
                addView(TextView(this@SenderActivity).apply {
                    text = if (netInfo.ipv4Addresses.isEmpty()) {
                        "No active local IPv4 interface detected."
                    } else {
                        netInfo.ipv4Addresses.joinToString("\n")
                    }
                    textSize = 13f
                    setTextColor(Color.parseColor("#CBD5E1"))
                    setPadding(0, 0, 0, dp(10))
                })

                if (engine.peerJson != null) {
                    addView(TextView(this@SenderActivity).apply {
                        text = "Manual IPv4 fallback (Hotspot / LAN)"
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(Color.WHITE)
                    })
                    addView(TextView(this@SenderActivity).apply {
                        text = "Optional: if your hotspot blocks mDNS multicast, enter your PC's local IPv4 address."
                        textSize = 12f
                        setTextColor(Color.parseColor("#94A3B8"))
                        setPadding(0, dp(2), 0, dp(6))
                    })
                    val ipEdit = makeStyledInput(
                        hintText = "Auto (mDNS + last seen)",
                        initialText = manualIpDraft,
                        minLinesCount = 1
                    ) { manualIpDraft = it }
                    addView(ipEdit, LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
                    ).apply { bottomMargin = dp(8) })
                    addView(makeSecondaryButton("Save & probe") {
                        engine.setManualPeerIp(manualIpDraft)
                        engine.probePeer()
                    })
                }
            }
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
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                    engine.sendFiles(uris)
                }
            }
            REQ_PICK_TREE -> {
                val uri = data.data ?: return
                try {
                    engine.saf.grantTree(uri)
                    forceRebuild = true
                    render()
                } catch (e: Exception) {
                    AlertDialog.Builder(this).setMessage(e.message).setPositiveButton("OK", null).show()
                }
            }
        }
    }

    private fun queryUriNameAndSize(uri: Uri): Pair<String, Long?> {
        var name = "Selected file"
        var size: Long? = null
        try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
                ?.use { c ->
                    if (c.moveToFirst()) {
                        val nameIdx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        val sizeIdx = c.getColumnIndex(OpenableColumns.SIZE)
                        if (nameIdx >= 0) {
                            c.getString(nameIdx)?.takeIf { it.isNotBlank() }?.let { name = it }
                        }
                        if (sizeIdx >= 0 && !c.isNull(sizeIdx)) {
                            size = c.getLong(sizeIdx)
                        }
                    }
                }
        } catch (_: Exception) {
        }
        return name to size
    }

    private fun decodePreviewBitmap(uri: Uri, name: String): Bitmap? {
        return try {
            val mime = contentResolver.getType(uri) ?: ""
            if (!mime.startsWith("image/") && !guessMime(name).startsWith("image/")) return null
            contentResolver.openInputStream(uri)?.use { stream ->
                val opts = BitmapFactory.Options().apply { inSampleSize = 4 }
                BitmapFactory.decodeStream(stream, null, opts)
            }
        } catch (_: Exception) {
            null
        }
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

    private fun isHttpUrl(value: String): Boolean {
        val lower = value.trim().lowercase()
        return lower.startsWith("http://") || lower.startsWith("https://")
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
        if (!isHttpUrl(trimmed)) {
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
