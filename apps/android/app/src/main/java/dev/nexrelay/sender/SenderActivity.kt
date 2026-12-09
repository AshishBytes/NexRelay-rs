package dev.nexrelay.sender

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.text.Editable
import android.text.TextUtils
import android.text.TextWatcher
import android.util.LruCache
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.webkit.MimeTypeMap
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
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

        private val COL_BG = Color.parseColor("#F8FAFC")
        private val COL_SURFACE = Color.parseColor("#FFFFFF")
        private val COL_SECONDARY = Color.parseColor("#F1F5F9")
        private val COL_BORDER = Color.parseColor("#E2E8F0")
        private val COL_BORDER_INPUT = Color.parseColor("#CBD5E1")
        private val COL_TEXT_PRIMARY = Color.parseColor("#0F172A")
        private val COL_TEXT_SECONDARY = Color.parseColor("#475569")
        private val COL_TEXT_MUTED = Color.parseColor("#64748B")
        private val COL_BLUE = Color.parseColor("#2563EB")
        private val COL_BLUE_SOFT = Color.parseColor("#EFF6FF")
        private val COL_BLUE_BORDER = Color.parseColor("#BFDBFE")
        private val COL_GREEN_BG = Color.parseColor("#ECFDF5")
        private val COL_GREEN_ACCENT = Color.parseColor("#10B981")
        private val COL_GREEN_TEXT = Color.parseColor("#065F46")
        private val COL_AMBER_BG = Color.parseColor("#FFFBEB")
        private val COL_AMBER_ACCENT = Color.parseColor("#F59E0B")
        private val COL_AMBER_TEXT = Color.parseColor("#78350F")
        private val COL_RED_BG = Color.parseColor("#FEF2F2")
        private val COL_RED_ACCENT = Color.parseColor("#EF4444")
        private val COL_RED_TEXT = Color.parseColor("#991B1B")
        private val COL_SCRIM = Color.parseColor("#660F172A")
    }

    private enum class MainTab { WORKSPACE, FILES, DEVICES }
    private enum class FilesSub { PHONE_FILES, FOLDER_SYNC, DOWNLOADS }

    private data class StatusVisual(
        val label: String,
        val bg: Int,
        val border: Int,
        val dot: Int,
        val text: Int
    )

    private lateinit var engine: RelayEngine
    private var tab = MainTab.WORKSPACE
    private var filesSub = FilesSub.PHONE_FILES

    // Root & chrome views
    private lateinit var mainColumn: LinearLayout
    private lateinit var topHeaderBar: LinearLayout
    private lateinit var headerTitleView: TextView
    private lateinit var headerPlatformTag: TextView
    private lateinit var headerStatusPill: LinearLayout
    private lateinit var headerStatusDot: View
    private lateinit var headerStatusLabel: TextView
    private lateinit var headerAddDeviceBtn: TextView

    private lateinit var errorBannerCard: LinearLayout
    private lateinit var errorBannerText: TextView
    private lateinit var activeTransferCard: LinearLayout
    private lateinit var activeTransferText: TextView
    private lateinit var activeTransferBar: ProgressBar
    private lateinit var activeCancelBtn: Button

    private lateinit var contentScroll: ScrollView
    private lateinit var contentContainer: LinearLayout
    private lateinit var workspaceComposerBar: LinearLayout
    private lateinit var composerStagedRow: LinearLayout
    private lateinit var workspaceComposerEdit: EditText
    private lateinit var bottomNavBar: LinearLayout

    // Share preview bottom sheet overlay
    private lateinit var sharePreviewOverlay: FrameLayout
    private lateinit var sharePreviewSheet: LinearLayout
    private lateinit var sharePreviewTitle: TextView
    private lateinit var sharePreviewItemsHost: LinearLayout
    private lateinit var sharePreviewDestLabel: TextView
    private lateinit var sharePreviewDestDot: View
    private lateinit var sharePreviewDestState: TextView
    private lateinit var sharePreviewUnpairedNote: LinearLayout
    private lateinit var sharePreviewSendBtn: Button

    // In-app image preview modal overlay
    private lateinit var imagePreviewOverlay: FrameLayout
    private lateinit var imagePreviewTitle: TextView
    private lateinit var imagePreviewMeta: TextView
    private lateinit var imagePreviewImage: ImageView
    private lateinit var imagePreviewActionsRow: LinearLayout
    private lateinit var imagePreviewOpenBtn: Button
    private lateinit var imagePreviewSaveBtn: Button
    private lateinit var imagePreviewSentNote: TextView

    private data class NavItemViews(val container: LinearLayout, val icon: ImageView, val label: TextView)
    private val navViews = mutableMapOf<MainTab, NavItemViews>()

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
    private var clipboardHistoryExpanded: Boolean = true
    private val sessionRevokedRoots = mutableListOf<SafVault.GrantedRoot>()
    private var previewingImageItem: InboxStore.InboxItem? = null
    private var previewingImageLocalPath: String? = null

    // Incremental workspace refresh state so background events do not reset EditText focus/cursor
    private var renderedTab: MainTab? = null
    private var renderedWorkspaceSig: String? = null
    private var forceRebuild: Boolean = true
    private var timelineListHost: LinearLayout? = null
    private var workspaceSearchEdit: EditText? = null
    private var renderedShareUrisRef: List<Uri>? = null

    private val thumbCache = LruCache<String, Bitmap>(40)
    private val observer: () -> Unit = { render() }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    private fun peerDisplayName(): String = engine.peerName.ifBlank { "My PC" }

    private fun cardDrawable(
        bg: Int = COL_SURFACE,
        stroke: Int = COL_BORDER,
        radiusDp: Int = 14
    ): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            setStroke(dp(1), stroke)
            cornerRadius = dp(radiusDp).toFloat()
        }
    }

    private fun pillDrawable(bg: Int, radiusDp: Int = 20, stroke: Int? = null): GradientDrawable {
        return GradientDrawable().apply {
            setColor(bg)
            if (stroke != null) setStroke(dp(1), stroke)
            cornerRadius = dp(radiusDp).toFloat()
        }
    }

    private fun topBorderSurfaceDrawable(bg: Int = COL_SURFACE, border: Int = COL_BORDER): Drawable {
        val line = GradientDrawable().apply { setColor(border) }
        val fill = GradientDrawable().apply { setColor(bg) }
        return LayerDrawable(arrayOf(line, fill)).apply {
            setLayerInset(1, 0, dp(1), 0, 0)
        }
    }

    private fun bottomBorderSurfaceDrawable(bg: Int = COL_SURFACE, border: Int = COL_BORDER): Drawable {
        val line = GradientDrawable().apply { setColor(border) }
        val fill = GradientDrawable().apply { setColor(bg) }
        return LayerDrawable(arrayOf(line, fill)).apply {
            setLayerInset(1, 0, 0, 0, dp(1))
        }
    }

    private fun topRoundedSheetDrawable(bg: Int = COL_SURFACE, radiusDp: Int = 22): GradientDrawable {
        val r = dp(radiusDp).toFloat()
        return GradientDrawable().apply {
            setColor(bg)
            cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
        }
    }

    private fun lightAlertBuilder(): AlertDialog.Builder {
        return AlertDialog.Builder(this, android.R.style.Theme_Material_Light_Dialog_Alert)
    }

    private fun resolveConnectionVisual(): StatusVisual {
        val state = engine.deviceStateLabel()
        return when {
            engine.peerJson == null -> StatusVisual(
                label = "Not paired",
                bg = COL_SECONDARY,
                border = COL_BORDER,
                dot = COL_TEXT_MUTED,
                text = COL_TEXT_SECONDARY
            )
            state.startsWith("Reachable") -> {
                val transport = state.substringAfter("· ", "Local Wi-Fi").trim()
                StatusVisual(
                    label = transport,
                    bg = COL_GREEN_BG,
                    border = COL_GREEN_ACCENT,
                    dot = COL_GREEN_ACCENT,
                    text = COL_GREEN_TEXT
                )
            }
            state.startsWith("Listening") -> StatusVisual(
                label = "Listening",
                bg = COL_AMBER_BG,
                border = COL_AMBER_ACCENT,
                dot = COL_AMBER_ACCENT,
                text = COL_AMBER_TEXT
            )
            else -> StatusVisual(
                label = "Offline",
                bg = COL_AMBER_BG,
                border = COL_AMBER_ACCENT,
                dot = COL_AMBER_ACCENT,
                text = COL_AMBER_TEXT
            )
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        engine = (application as NexRelayApp).engine
        manualIpDraft = engine.getManualPeerIp()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 100)
        }

        val rootFrame = FrameLayout(this).apply {
            setBackgroundColor(COL_BG)
        }

        mainColumn = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(COL_BG)
        }

        // White top bar (adapts per active tab)
        topHeaderBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = bottomBorderSurfaceDrawable(COL_SURFACE, COL_BORDER)
            setPadding(dp(16), dp(10), dp(16), dp(10))
        }

        val leftHeaderGroup = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        headerTitleView = TextView(this).apply {
            text = peerDisplayName()
            textSize = 19f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        headerPlatformTag = TextView(this).apply {
            text = "Windows"
            textSize = 11f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_SECONDARY)
            background = pillDrawable(COL_SECONDARY, 12, COL_BORDER)
            setPadding(dp(8), dp(3), dp(8), dp(3))
        }
        leftHeaderGroup.addView(headerTitleView, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { rightMargin = dp(8) })
        leftHeaderGroup.addView(headerPlatformTag)
        topHeaderBar.addView(leftHeaderGroup, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })

        headerStatusPill = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(10), dp(6), dp(10), dp(6))
            setOnClickListener { switchTab(MainTab.DEVICES) }
        }
        headerStatusDot = View(this)
        headerStatusLabel = TextView(this).apply {
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        headerStatusPill.addView(headerStatusDot, LinearLayout.LayoutParams(dp(7), dp(7)).apply {
            rightMargin = dp(6)
        })
        headerStatusPill.addView(headerStatusLabel)
        topHeaderBar.addView(headerStatusPill)

        headerAddDeviceBtn = TextView(this).apply {
            text = "+ Add device"
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            background = pillDrawable(COL_BLUE, 18)
            setPadding(dp(12), dp(7), dp(12), dp(7))
            visibility = View.GONE
            setOnClickListener { launchQrScanner() }
        }
        topHeaderBar.addView(headerAddDeviceBtn)
        mainColumn.addView(topHeaderBar)

        // Dismissible error notice
        errorBannerCard = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(COL_RED_BG, COL_RED_ACCENT, 10)
            setPadding(dp(12), dp(8), dp(10), dp(8))
            visibility = View.GONE
        }
        errorBannerText = TextView(this).apply {
            textSize = 13f
            setTextColor(COL_RED_TEXT)
        }
        val dismissErrorBtn = Button(this).apply {
            text = "Dismiss"
            isAllCaps = false
            textSize = 12f
            setTextColor(COL_RED_TEXT)
            background = pillDrawable(COL_SURFACE, 8, Color.parseColor("#FECACA"))
            minHeight = dp(34)
            minWidth = 0
            setPadding(dp(10), dp(4), dp(10), dp(4))
            setOnClickListener { engine.clearError() }
        }
        errorBannerCard.addView(errorBannerText, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        errorBannerCard.addView(dismissErrorBtn)
        mainColumn.addView(errorBannerCard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { setMargins(dp(14), dp(8), dp(14), dp(2)) })

        // Active transfer progress bar
        activeTransferCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(COL_BLUE_SOFT, COL_BLUE_BORDER, 10)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            visibility = View.GONE
        }
        val activeRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        activeTransferText = TextView(this).apply {
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
        }
        activeCancelBtn = Button(this).apply {
            text = "Cancel"
            isAllCaps = false
            textSize = 12f
            setTextColor(COL_BLUE)
            background = pillDrawable(COL_SURFACE, 8, COL_BLUE_BORDER)
            minHeight = dp(34)
            minWidth = 0
            setPadding(dp(10), dp(4), dp(10), dp(4))
            setOnClickListener { engine.cancelActiveTransfer() }
        }
        activeRow.addView(activeTransferText, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        activeRow.addView(activeCancelBtn)
        activeTransferBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progressTintList = ColorStateList.valueOf(COL_BLUE)
            indeterminateTintList = ColorStateList.valueOf(COL_BLUE)
            progressBackgroundTintList = ColorStateList.valueOf(Color.parseColor("#DBEAFE"))
            setPadding(0, dp(6), 0, 0)
        }
        activeTransferCard.addView(activeRow)
        activeTransferCard.addView(activeTransferBar)
        mainColumn.addView(activeTransferCard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { setMargins(dp(14), dp(8), dp(14), dp(2)) })

        // Main Scrollable Area
        contentScroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(COL_BG)
        }
        contentContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(14), dp(12), dp(14), dp(16))
        }
        contentScroll.addView(contentContainer)
        mainColumn.addView(contentScroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))

        // Unified Bottom Composer (Workspace only)
        buildWorkspaceComposer()
        mainColumn.addView(workspaceComposerBar)

        // 3-Tab Touch-Friendly Bottom Navigation Bar
        bottomNavBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = topBorderSurfaceDrawable(COL_SURFACE, COL_BORDER)
            setPadding(dp(10), dp(6), dp(10), dp(8))
        }
        val tabs = listOf(
            MainTab.WORKSPACE to "Workspace",
            MainTab.FILES to "Files",
            MainTab.DEVICES to "Devices"
        )
        for ((t, title) in tabs) {
            val itemContainer = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                minimumHeight = dp(50)
                setPadding(dp(8), dp(6), dp(8), dp(6))
                setOnClickListener { switchTab(t) }
            }
            val iconView = ImageView(this).apply {
                scaleType = ImageView.ScaleType.FIT_CENTER
            }
            val labelView = TextView(this).apply {
                text = title
                textSize = 11.5f
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                gravity = Gravity.CENTER
            }
            itemContainer.addView(iconView, LinearLayout.LayoutParams(dp(20), dp(20)).apply {
                bottomMargin = dp(3)
            })
            itemContainer.addView(labelView)
            navViews[t] = NavItemViews(itemContainer, iconView, labelView)
            bottomNavBar.addView(itemContainer, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                rightMargin = if (t != MainTab.DEVICES) dp(6) else 0
            })
        }
        mainColumn.addView(bottomNavBar)
        rootFrame.addView(mainColumn, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT
        ))

        // Share Preview Bottom Sheet Modal Overlay
        buildSharePreviewOverlay()
        rootFrame.addView(sharePreviewOverlay, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT
        ))

        // In-App Image Preview Modal Overlay
        buildImagePreviewOverlay()
        rootFrame.addView(imagePreviewOverlay, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT
        ))

        setContentView(rootFrame)
        configureLightSystemBars(rootFrame)
        handleIncomingIntent(intent)
        engine.addObserver(observer)
        render()
    }

    private fun configureLightSystemBars(rootFrame: View) {
        @Suppress("DEPRECATION")
        window.statusBarColor = COL_SURFACE
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            window.navigationBarColor = COL_SURFACE
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.decorView.post {
                window.insetsController?.setSystemBarsAppearance(
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                        WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS,
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                        WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
                )
            }
        } else {
            @Suppress("DEPRECATION")
            val baseFlags = window.decorView.systemUiVisibility or View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
            @Suppress("DEPRECATION")
            val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                baseFlags or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            } else {
                baseFlags
            }
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = flags
        }

        rootFrame.setOnApplyWindowInsetsListener { _, insets ->
            val topInset: Int
            val bottomInset: Int
            val leftInset: Int
            val rightInset: Int
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val sysAndIme = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                topInset = sysAndIme.top
                bottomInset = sysAndIme.bottom
                leftInset = sysAndIme.left
                rightInset = sysAndIme.right
            } else {
                @Suppress("DEPRECATION")
                topInset = insets.systemWindowInsetTop
                @Suppress("DEPRECATION")
                bottomInset = insets.systemWindowInsetBottom
                @Suppress("DEPRECATION")
                leftInset = insets.systemWindowInsetLeft
                @Suppress("DEPRECATION")
                rightInset = insets.systemWindowInsetRight
            }
            topHeaderBar.setPadding(dp(16), dp(10) + topInset, dp(16), dp(10))
            mainColumn.setPadding(leftInset, 0, rightInset, bottomInset)
            sharePreviewSheet.setPadding(dp(18), dp(10), dp(18), dp(18) + bottomInset)
            imagePreviewOverlay.setPadding(
                dp(16) + leftInset,
                dp(16) + topInset,
                dp(16) + rightInset,
                dp(16) + bottomInset
            )
            insets
        }
    }

    private fun buildWorkspaceComposer() {
        workspaceComposerBar = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = topBorderSurfaceDrawable(COL_SURFACE, COL_BORDER)
            setPadding(dp(12), dp(8), dp(12), dp(10))
        }

        composerStagedRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(0, 0, 0, dp(6))
        }
        composerStagedRow.addView(makeBadge("Shared text/link ready", COL_BLUE_SOFT, COL_BLUE, COL_BLUE_BORDER))
        composerStagedRow.addView(View(this), LinearLayout.LayoutParams(0, 0, 1f))
        composerStagedRow.addView(makeCompactChipButton("Clear") {
            pendingShareText = null
            noteDraft = ""
            workspaceComposerEdit.setText("")
            forceRebuild = true
            render()
        })
        workspaceComposerBar.addView(composerStagedRow)

        // Top quick-action row: + Attach, Send clipboard, Paste
        val quickRow = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
        }
        val quickButtons = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        quickButtons.addView(
            makeCompactChipButton("+ Attach") { pickFiles() },
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(6)
            }
        )
        quickButtons.addView(
            makeCompactChipButton(
                label = "Send clipboard",
                bg = COL_BLUE_SOFT,
                border = COL_BLUE_BORDER,
                fg = COL_BLUE
            ) { engine.sendClipboardNow() },
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                rightMargin = dp(6)
            }
        )
        quickButtons.addView(makeCompactChipButton("Paste") {
            val cm = getSystemService(ClipboardManager::class.java)
            val t = cm?.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString()
            if (!t.isNullOrEmpty()) {
                noteDraft = t
                workspaceComposerEdit.setText(t)
                workspaceComposerEdit.setSelection(t.length)
            }
        })
        quickRow.addView(quickButtons)
        workspaceComposerBar.addView(quickRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(8) })

        // Input row: EditText + Send button
        val inputRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.BOTTOM
        }
        workspaceComposerEdit = EditText(this).apply {
            hint = "Write a note or paste a link (https://...)…"
            setText(noteDraft)
            minLines = 1
            maxLines = 4
            textSize = 14f
            setTextColor(COL_TEXT_PRIMARY)
            setHintTextColor(COL_TEXT_MUTED)
            background = cardDrawable(COL_BG, COL_BORDER_INPUT, 12)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    noteDraft = s?.toString() ?: ""
                }
            })
        }
        val sendBtn = Button(this).apply {
            text = "Send"
            isAllCaps = false
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            background = pillDrawable(COL_BLUE, 12)
            minHeight = dp(42)
            minWidth = 0
            setPadding(dp(16), dp(8), dp(16), dp(8))
            setOnClickListener {
                val text = noteDraft.trim()
                if (text.isNotEmpty()) {
                    if (engine.peerJson == null) {
                        engine.sendTextItem("Text", text)
                        return@setOnClickListener
                    }
                    noteDraft = ""
                    pendingShareText = null
                    workspaceComposerEdit.setText("")
                    forceRebuild = true
                    engine.sendTextItem("Text", text)
                }
            }
        }
        inputRow.addView(workspaceComposerEdit, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        inputRow.addView(sendBtn)
        workspaceComposerBar.addView(inputRow)
    }

    private fun buildSharePreviewOverlay() {
        sharePreviewOverlay = FrameLayout(this).apply {
            setBackgroundColor(COL_SCRIM)
            visibility = View.GONE
            isClickable = true
            setOnClickListener { dismissSharePreview() }
        }

        sharePreviewSheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = topRoundedSheetDrawable(COL_SURFACE, 22)
            setPadding(dp(18), dp(10), dp(18), dp(18))
            isClickable = true
        }

        // Handle pill
        val handle = View(this).apply {
            background = pillDrawable(COL_BORDER_INPUT, 4)
        }
        sharePreviewSheet.addView(handle, LinearLayout.LayoutParams(dp(40), dp(4)).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            bottomMargin = dp(12)
        })

        // Sheet header
        val headerRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        sharePreviewTitle = TextView(this).apply {
            text = "Share Preview"
            textSize = 18f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
        }
        val closeBtn = TextView(this).apply {
            text = "✕"
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_SECONDARY)
            gravity = Gravity.CENTER
            background = pillDrawable(COL_SECONDARY, 16, COL_BORDER)
            setOnClickListener { dismissSharePreview() }
        }
        headerRow.addView(sharePreviewTitle, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        headerRow.addView(closeBtn, LinearLayout.LayoutParams(dp(34), dp(34)))
        sharePreviewSheet.addView(headerRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        // Preview scroll body
        val previewScroll = ScrollView(this).apply {
            isVerticalScrollBarEnabled = true
        }
        sharePreviewItemsHost = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        previewScroll.addView(sharePreviewItemsHost)
        sharePreviewSheet.addView(previewScroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply {
            bottomMargin = dp(12)
        })

        // Destination card with live connection dot
        val destCard = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(COL_BG, COL_BORDER, 12)
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }
        sharePreviewDestLabel = TextView(this).apply {
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        sharePreviewDestDot = View(this)
        sharePreviewDestState = TextView(this).apply {
            textSize = 12f
            setTypeface(null, Typeface.BOLD)
        }
        destCard.addView(sharePreviewDestLabel, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        destCard.addView(sharePreviewDestDot, LinearLayout.LayoutParams(dp(8), dp(8)).apply {
            rightMargin = dp(6)
        })
        destCard.addView(sharePreviewDestState)
        sharePreviewSheet.addView(destCard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(8) })

        sharePreviewUnpairedNote = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = cardDrawable(COL_AMBER_BG, COL_AMBER_ACCENT, 10)
            setPadding(dp(10), dp(8), dp(10), dp(8))
            visibility = View.GONE
        }
        sharePreviewUnpairedNote.addView(TextView(this).apply {
            text = "Pair a Windows PC under Devices first."
            textSize = 12.5f
            setTextColor(COL_AMBER_TEXT)
        }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
        sharePreviewUnpairedNote.addView(makeCompactChipButton("Devices", COL_SURFACE, COL_AMBER_ACCENT, COL_AMBER_TEXT) {
            dismissSharePreview()
            switchTab(MainTab.DEVICES)
        })
        sharePreviewSheet.addView(sharePreviewUnpairedNote, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(10) })

        sharePreviewSendBtn = makePrimaryButton("Send") {
            if (engine.peerJson == null) {
                engine.sendFiles(pendingShareUris)
                return@makePrimaryButton
            }
            val toSend = pendingShareUris
            pendingShareUris = emptyList()
            renderedShareUrisRef = null
            forceRebuild = true
            engine.sendFiles(toSend)
        }
        sharePreviewSheet.addView(sharePreviewSendBtn, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ))

        sharePreviewOverlay.addView(sharePreviewSheet, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM
        ))
    }

    private fun buildImagePreviewOverlay() {
        imagePreviewOverlay = FrameLayout(this).apply {
            setBackgroundColor(COL_SCRIM)
            visibility = View.GONE
            isClickable = true
            setPadding(dp(16), dp(16), dp(16), dp(16))
            setOnClickListener { dismissImagePreview() }
        }

        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(COL_SURFACE, COL_BORDER, 18)
            setPadding(dp(16), dp(14), dp(16), dp(16))
            isClickable = true
        }

        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val titleCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        imagePreviewTitle = TextView(this).apply {
            textSize = 16f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        imagePreviewMeta = TextView(this).apply {
            textSize = 12f
            setTextColor(COL_TEXT_MUTED)
            setPadding(0, dp(2), 0, 0)
        }
        titleCol.addView(imagePreviewTitle)
        titleCol.addView(imagePreviewMeta)
        val closeBtn = TextView(this).apply {
            text = "✕"
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_SECONDARY)
            gravity = Gravity.CENTER
            background = pillDrawable(COL_SECONDARY, 16, COL_BORDER)
            setOnClickListener { dismissImagePreview() }
        }
        topRow.addView(titleCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        topRow.addView(closeBtn, LinearLayout.LayoutParams(dp(34), dp(34)))
        card.addView(topRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        val imgFrame = FrameLayout(this).apply {
            background = cardDrawable(COL_BG, COL_BORDER, 12)
            setPadding(dp(6), dp(6), dp(6), dp(6))
        }
        imagePreviewImage = ImageView(this).apply {
            scaleType = ImageView.ScaleType.FIT_CENTER
            adjustViewBounds = true
            maxHeight = dp(360)
        }
        imgFrame.addView(imagePreviewImage, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER
        ))
        card.addView(imgFrame, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        imagePreviewActionsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        imagePreviewOpenBtn = makeSecondaryButton("Open externally") {
            val item = previewingImageItem ?: return@makeSecondaryButton
            val path = previewingImageLocalPath ?: return@makeSecondaryButton
            openLocalFile(path, item.title)
        }
        imagePreviewSaveBtn = makePrimaryButton("Save to Downloads") {
            val item = previewingImageItem ?: return@makePrimaryButton
            val path = previewingImageLocalPath ?: return@makePrimaryButton
            exportToDownloadsWithDialog(path, item.title)
        }
        imagePreviewActionsRow.addView(imagePreviewOpenBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
            rightMargin = dp(8)
        })
        imagePreviewActionsRow.addView(imagePreviewSaveBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        card.addView(imagePreviewActionsRow)

        imagePreviewSentNote = TextView(this).apply {
            textSize = 12.5f
            setTextColor(COL_TEXT_MUTED)
            visibility = View.GONE
        }
        card.addView(imagePreviewSentNote)

        imagePreviewOverlay.addView(card, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER
        ))
    }

    private fun showImagePreview(item: InboxStore.InboxItem, displayPath: String, localPath: String?) {
        val bmp = decodeFullPreviewBitmap(displayPath) ?: return
        previewingImageItem = item
        previewingImageLocalPath = localPath
        imagePreviewTitle.text = item.title
        val sizePart = item.sizeBytes?.let { " · ${engine.formatBytes(it)}" } ?: ""
        imagePreviewMeta.text = "${item.arrived}$sizePart"
        imagePreviewImage.setImageBitmap(bmp)
        if (localPath != null) {
            imagePreviewActionsRow.visibility = View.VISIBLE
            imagePreviewSentNote.visibility = View.GONE
        } else {
            imagePreviewActionsRow.visibility = View.GONE
            val peer = item.sender.ifBlank { peerDisplayName() }
            imagePreviewSentNote.text = "Sent to $peer · Cached preview thumbnail"
            imagePreviewSentNote.visibility = View.VISIBLE
        }
        imagePreviewOverlay.visibility = View.VISIBLE
    }

    private fun dismissImagePreview() {
        imagePreviewOverlay.visibility = View.GONE
        previewingImageItem = null
        previewingImageLocalPath = null
        imagePreviewImage.setImageDrawable(null)
    }

    private fun dismissSharePreview() {
        pendingShareUris = emptyList()
        renderedShareUrisRef = null
        sharePreviewOverlay.visibility = View.GONE
        forceRebuild = true
        render()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (imagePreviewOverlay.visibility == View.VISIBLE) {
            dismissImagePreview()
            return
        }
        if (pendingShareUris.isNotEmpty()) {
            dismissSharePreview()
            return
        }
        @Suppress("DEPRECATION")
        super.onBackPressed()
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
                    renderedShareUrisRef = null
                    pendingShareText = null
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                } else if (!text.isNullOrBlank()) {
                    pendingShareText = text
                    noteDraft = text
                    if (::workspaceComposerEdit.isInitialized) {
                        workspaceComposerEdit.setText(text)
                        workspaceComposerEdit.setSelection(text.length)
                    }
                    pendingShareUris = emptyList()
                    renderedShareUrisRef = null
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
                    renderedShareUrisRef = null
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
        return "${engine.peerJson != null}|${peerDisplayName()}|${pendingShareText != null}|$inboxCategory"
    }

    private fun updateHeaderChrome() {
        val visual = resolveConnectionVisual()
        headerStatusPill.background = pillDrawable(visual.bg, 20, visual.border)
        headerStatusDot.background = pillDrawable(visual.dot, 10)
        headerStatusLabel.text = visual.label
        headerStatusLabel.setTextColor(visual.text)

        when (tab) {
            MainTab.WORKSPACE -> {
                headerTitleView.text = peerDisplayName()
                headerPlatformTag.visibility = View.VISIBLE
                headerStatusPill.visibility = View.VISIBLE
                headerAddDeviceBtn.visibility = View.GONE
            }
            MainTab.FILES -> {
                headerTitleView.text = "Files"
                headerPlatformTag.visibility = View.GONE
                headerStatusPill.visibility = View.VISIBLE
                headerAddDeviceBtn.visibility = View.GONE
            }
            MainTab.DEVICES -> {
                headerTitleView.text = "Devices"
                headerPlatformTag.visibility = View.GONE
                headerStatusPill.visibility = View.GONE
                headerAddDeviceBtn.visibility = View.VISIBLE
            }
        }
    }

    private fun updateSharePreviewModal() {
        if (pendingShareUris.isEmpty()) {
            sharePreviewOverlay.visibility = View.GONE
            renderedShareUrisRef = null
            return
        }
        sharePreviewOverlay.visibility = View.VISIBLE
        val peerName = peerDisplayName()
        val visual = resolveConnectionVisual()
        sharePreviewDestLabel.text = "Destination: $peerName"
        sharePreviewDestDot.background = pillDrawable(visual.dot, 10)
        sharePreviewDestState.text = visual.label
        sharePreviewDestState.setTextColor(visual.text)
        sharePreviewUnpairedNote.visibility = if (engine.peerJson == null) View.VISIBLE else View.GONE
        sharePreviewSendBtn.text = "Send to $peerName"

        if (renderedShareUrisRef === pendingShareUris && sharePreviewItemsHost.childCount > 0) {
            return
        }
        renderedShareUrisRef = pendingShareUris
        sharePreviewItemsHost.removeAllViews()

        sharePreviewTitle.text = if (pendingShareUris.size == 1) {
            "Share Preview"
        } else {
            "Share Preview (${pendingShareUris.size} files)"
        }

        if (pendingShareUris.size == 1) {
            val uri = pendingShareUris.first()
            val (name, sizeBytes) = queryUriNameAndSize(uri)
            val bmp = decodePreviewBitmap(uri, name, targetMaxPx = 720)
            if (bmp != null) {
                val imgFrame = FrameLayout(this).apply {
                    background = cardDrawable(COL_BG, COL_BORDER, 14)
                    setPadding(dp(6), dp(6), dp(6), dp(6))
                }
                imgFrame.addView(ImageView(this).apply {
                    setImageBitmap(bmp)
                    scaleType = ImageView.ScaleType.FIT_CENTER
                    adjustViewBounds = true
                    maxHeight = dp(210)
                    clipToOutline = true
                    outlineProvider = roundedOutlineProvider(10)
                }, FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER
                ))
                sharePreviewItemsHost.addView(imgFrame, LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(10) })
            }
            val metaRow = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background = cardDrawable(COL_BG, COL_BORDER, 12)
                setPadding(dp(12), dp(10), dp(12), dp(10))
            }
            if (bmp == null) {
                metaRow.addView(makeBadge(fileExtBadge(name), COL_BLUE_SOFT, COL_BLUE, COL_BLUE_BORDER),
                    LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                        rightMargin = dp(10)
                    })
            }
            val textCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            textCol.addView(TextView(this).apply {
                text = name
                textSize = 14.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
            })
            if (sizeBytes != null) {
                textCol.addView(TextView(this).apply {
                    text = engine.formatBytes(sizeBytes)
                    textSize = 12f
                    setTextColor(COL_TEXT_MUTED)
                })
            }
            metaRow.addView(textCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            sharePreviewItemsHost.addView(metaRow)
        } else {
            val capped = pendingShareUris.take(12)
            for (uri in capped) {
                val (name, sizeBytes) = queryUriNameAndSize(uri)
                val row = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    background = cardDrawable(COL_BG, COL_BORDER, 12)
                    setPadding(dp(10), dp(8), dp(10), dp(8))
                }
                val bmp = decodePreviewBitmap(uri, name, targetMaxPx = 192)
                if (bmp != null) {
                    row.addView(ImageView(this).apply {
                        setImageBitmap(bmp)
                        scaleType = ImageView.ScaleType.CENTER_CROP
                        clipToOutline = true
                        outlineProvider = roundedOutlineProvider(8)
                    }, LinearLayout.LayoutParams(dp(48), dp(48)).apply { rightMargin = dp(10) })
                } else {
                    row.addView(makeBadge(fileExtBadge(name), COL_BLUE_SOFT, COL_BLUE, COL_BLUE_BORDER),
                        LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                            rightMargin = dp(10)
                        })
                }
                val infoCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
                infoCol.addView(TextView(this).apply {
                    text = name
                    textSize = 13.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                })
                if (sizeBytes != null) {
                    infoCol.addView(TextView(this).apply {
                        text = engine.formatBytes(sizeBytes)
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                    })
                }
                row.addView(infoCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
                sharePreviewItemsHost.addView(row, LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = dp(6) })
            }
            if (pendingShareUris.size > capped.size) {
                sharePreviewItemsHost.addView(TextView(this).apply {
                    text = "+ ${pendingShareUris.size - capped.size} more file(s)"
                    textSize = 12.5f
                    setTextColor(COL_TEXT_MUTED)
                    setPadding(dp(4), dp(2), dp(4), dp(2))
                })
            }
        }
    }

    private fun render() {
        updateHeaderChrome()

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

        workspaceComposerBar.visibility = if (tab == MainTab.WORKSPACE) View.VISIBLE else View.GONE
        composerStagedRow.visibility = if (pendingShareText != null) View.VISIBLE else View.GONE

        for ((t, views) in navViews) {
            val active = (t == tab)
            val tint = if (active) COL_BLUE else COL_TEXT_MUTED
            views.container.background = pillDrawable(if (active) COL_BLUE_SOFT else Color.TRANSPARENT, 12)
            views.icon.setImageDrawable(NavIconDrawable(t, tint, dp(20)))
            views.label.setTextColor(tint)
            views.label.setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
        }

        updateSharePreviewModal()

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
        workspaceSearchEdit = null

        contentContainer.removeAllViews()
        when (tab) {
            MainTab.WORKSPACE -> renderWorkspace()
            MainTab.FILES -> renderFilesAndSync()
            MainTab.DEVICES -> renderDevices()
        }
    }

    private fun addSectionTitle(title: String) {
        contentContainer.addView(TextView(this).apply {
            text = title
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
            setPadding(dp(2), dp(2), dp(2), dp(8))
        })
    }

    private fun makeCard(
        bg: Int = COL_SURFACE,
        stroke: Int = COL_BORDER,
        radiusDp: Int = 14,
        block: LinearLayout.() -> Unit
    ): LinearLayout {
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(bg, stroke, radiusDp)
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
            textSize = 13.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(Color.WHITE)
            background = pillDrawable(COL_BLUE, 10)
            minHeight = dp(42)
            minWidth = 0
            setPadding(dp(14), dp(8), dp(14), dp(8))
            setOnClickListener { onClick() }
        }
    }

    private fun makeSecondaryButton(
        label: String,
        bg: Int = COL_SECONDARY,
        stroke: Int = COL_BORDER,
        fg: Int = COL_TEXT_PRIMARY,
        onClick: () -> Unit
    ): Button {
        return Button(this).apply {
            text = label
            isAllCaps = false
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(fg)
            background = cardDrawable(bg, stroke, 10)
            minHeight = dp(38)
            minWidth = 0
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { onClick() }
        }
    }

    private fun makeCompactChipButton(
        label: String,
        bg: Int = COL_SECONDARY,
        border: Int = COL_BORDER,
        fg: Int = COL_TEXT_PRIMARY,
        onClick: () -> Unit
    ): TextView {
        return TextView(this).apply {
            text = label
            textSize = 12.5f
            setTypeface(null, Typeface.BOLD)
            setTextColor(fg)
            background = pillDrawable(bg, 16, border)
            setPadding(dp(12), dp(7), dp(12), dp(7))
            setOnClickListener { onClick() }
        }
    }

    private fun makeBadge(
        label: String,
        bg: Int,
        fg: Int,
        stroke: Int? = null
    ): TextView {
        return TextView(this).apply {
            text = label
            textSize = 11f
            setTypeface(null, Typeface.BOLD)
            setTextColor(fg)
            background = pillDrawable(bg, 8, stroke)
            setPadding(dp(8), dp(3), dp(8), dp(3))
        }
    }

    private fun makeStyledInput(
        hintText: String,
        initialText: String,
        minLinesCount: Int = 1,
        bg: Int = COL_SURFACE,
        onChanged: (String) -> Unit
    ): EditText {
        return EditText(this).apply {
            hint = hintText
            setText(initialText)
            minLines = minLinesCount
            textSize = 14f
            setTextColor(COL_TEXT_PRIMARY)
            setHintTextColor(COL_TEXT_MUTED)
            background = cardDrawable(bg, COL_BORDER_INPUT, 10)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) { onChanged(s?.toString() ?: "") }
            })
        }
    }

    private fun makeLightSpinnerAdapter(items: List<String>): ArrayAdapter<String> {
        return object : ArrayAdapter<String>(this, android.R.layout.simple_spinner_item, items) {
            override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
                val tv = super.getView(position, convertView, parent) as TextView
                tv.setTextColor(COL_TEXT_PRIMARY)
                tv.textSize = 14f
                tv.setPadding(dp(10), dp(10), dp(10), dp(10))
                return tv
            }

            override fun getDropDownView(position: Int, convertView: View?, parent: ViewGroup): View {
                val tv = super.getDropDownView(position, convertView, parent) as TextView
                tv.setBackgroundColor(COL_SURFACE)
                tv.setTextColor(COL_TEXT_PRIMARY)
                tv.textSize = 14f
                tv.setPadding(dp(14), dp(12), dp(14), dp(12))
                return tv
            }
        }
    }

    private fun makeStyledSwitch(label: String, checked: Boolean, onToggle: (Boolean) -> Unit): Switch {
        val thumbStates = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(COL_BLUE, COL_SURFACE)
        )
        val trackStates = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(COL_BLUE_BORDER, COL_BORDER_INPUT)
        )
        return Switch(this).apply {
            text = label
            textSize = 14f
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
            thumbTintList = thumbStates
            trackTintList = trackStates
            isChecked = checked
            setOnCheckedChangeListener { _, isChecked -> onToggle(isChecked) }
        }
    }

    private fun roundedOutlineProvider(radiusDp: Int): ViewOutlineProvider {
        return object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) {
                outline.setRoundRect(0, 0, view.width, view.height, dp(radiusDp).toFloat())
            }
        }
    }

    private fun fileExtBadge(filename: String): String {
        val ext = filename.substringAfterLast('.', "").uppercase().take(5)
        return if (ext.isNotEmpty() && ext != filename.uppercase()) ext else "FILE"
    }

    private fun renderWorkspace() {
        if (engine.peerJson == null) {
            makeCard(bg = COL_SURFACE, stroke = COL_BORDER) {
                addView(TextView(this@SenderActivity).apply {
                    text = "No PC paired yet"
                    textSize = 15.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "Pair once under Devices to send files, screenshots, links, and clipboard items over local Wi-Fi or hotspot."
                    textSize = 13f
                    setTextColor(COL_TEXT_SECONDARY)
                    setPadding(0, dp(4), 0, dp(10))
                })
                addView(makePrimaryButton("Pair once under Devices") { switchTab(MainTab.DEVICES) })
            }
        }

        // Compact search box
        val searchEdit = makeStyledInput(
            hintText = "Search files, screenshots, links, notes, clipboard…",
            initialText = inboxSearch,
            minLinesCount = 1,
            bg = COL_SURFACE
        ) {
            inboxSearch = it
            refreshTimeline()
        }
        workspaceSearchEdit = searchEdit
        contentContainer.addView(searchEdit, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(8) })

        // Horizontal category filter chips
        val chipScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
        }
        val chipRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (cat in TIMELINE_CATEGORIES) {
            val active = inboxCategory == cat
            val chipBtn = TextView(this).apply {
                text = cat
                textSize = 12.5f
                setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
                setTextColor(if (active) Color.WHITE else COL_TEXT_SECONDARY)
                background = pillDrawable(
                    bg = if (active) COL_BLUE else COL_SURFACE,
                    radiusDp = 18,
                    stroke = if (active) COL_BLUE else COL_BORDER
                )
                setPadding(dp(13), dp(7), dp(13), dp(7))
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
                background = cardDrawable(COL_SURFACE, COL_BORDER)
                setPadding(dp(14), dp(14), dp(14), dp(14))
                addView(TextView(this@SenderActivity).apply {
                    text = if (allItems.isEmpty()) {
                        "No activity yet. Attach a file, write a note, or share from another app."
                    } else {
                        "No matching items."
                    }
                    textSize = 13.5f
                    setTextColor(COL_TEXT_MUTED)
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

    private fun decodeFullPreviewBitmap(path: String): Bitmap? {
        val file = File(path)
        if (!file.exists()) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
        var sample = 1
        while (maxDim / sample > 1080) {
            sample *= 2
        }
        return BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample })
    }

    private fun buildTimelineCardView(item: InboxStore.InboxItem): View {
        val isSent = item.direction == "sent"
        val cardBorder = if (isSent) COL_BORDER_INPUT else COL_BORDER

        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardDrawable(COL_SURFACE, cardBorder, 14)
            setPadding(dp(12), dp(10), dp(12), dp(10))
        }

        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }

        val localPath = item.filePath?.takeIf { File(it).exists() }
        val thumbPath = localPath ?: engine.store.thumbFileFor(item.id).takeIf { it.exists() }?.absolutePath
        if (thumbPath != null && item.category in setOf("Screenshot", "Photo")) {
            val bmp = loadCachedThumbnail(thumbPath)
            if (bmp != null) {
                topRow.addView(ImageView(this).apply {
                    setImageBitmap(bmp)
                    scaleType = ImageView.ScaleType.CENTER_CROP
                    clipToOutline = true
                    outlineProvider = roundedOutlineProvider(10)
                    setOnClickListener { showImagePreview(item, thumbPath, localPath) }
                }, LinearLayout.LayoutParams(dp(60), dp(60)).apply { rightMargin = dp(10) })
            }
        }

        val textCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        textCol.addView(TextView(this).apply {
            text = item.title
            textSize = 14.5f
            maxLines = 4
            ellipsize = TextUtils.TruncateAt.END
            setTypeface(null, Typeface.BOLD)
            setTextColor(COL_TEXT_PRIMARY)
        })

        // Badges row: Direction + Category + Delivery Status
        val peer = item.sender.ifBlank { peerDisplayName() }
        val dirLabel = if (isSent) "To $peer" else "From $peer"
        val (dirBg, dirFg) = if (isSent) COL_BLUE_SOFT to COL_BLUE else COL_SECONDARY to COL_TEXT_SECONDARY

        val (statusLabel, statusBg, statusFg) = when (item.receipt) {
            "sending" -> Triple("Sending", COL_AMBER_BG, COL_AMBER_TEXT)
            "failed" -> Triple("Failed", COL_RED_BG, COL_RED_TEXT)
            else -> Triple("Delivered", COL_GREEN_BG, COL_GREEN_TEXT)
        }

        val badgeFlow = FlowLayout(this, dp(6), dp(5)).apply {
            setPadding(0, dp(6), 0, dp(4))
        }
        badgeFlow.addView(makeBadge(dirLabel, dirBg, dirFg))
        badgeFlow.addView(makeBadge(item.category, COL_SECONDARY, COL_TEXT_SECONDARY))
        badgeFlow.addView(makeBadge(statusLabel, statusBg, statusFg))
        textCol.addView(badgeFlow)

        val sizePart = item.sizeBytes?.let { " · ${engine.formatBytes(it)}" } ?: ""
        textCol.addView(TextView(this).apply {
            text = "${item.arrived}$sizePart"
            textSize = 12f
            setTextColor(COL_TEXT_MUTED)
        })

        if (item.receipt == "failed" && !item.statusDetail.isNullOrBlank()) {
            textCol.addView(TextView(this).apply {
                text = item.statusDetail
                textSize = 12f
                setTextColor(COL_RED_TEXT)
                setPadding(0, dp(3), 0, 0)
            })
        }

        topRow.addView(textCol, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        card.addView(topRow)

        val actions = FlowLayout(this, dp(8), dp(6)).apply {
            setPadding(0, dp(8), 0, 0)
        }
        if (localPath != null) {
            actions.addView(makeSecondaryButton("Open") { openLocalFile(localPath, item.title) })
            actions.addView(makeSecondaryButton("Save") { exportToDownloadsWithDialog(localPath, item.title) })
        } else if (item.kind != "file") {
            if (item.category == "Link" || isHttpUrl(item.title)) {
                actions.addView(makeSecondaryButton(
                    label = "Open link",
                    bg = COL_BLUE_SOFT,
                    stroke = COL_BLUE_BORDER,
                    fg = COL_BLUE
                ) { openValidatedLink(item.title) })
            }
            actions.addView(makeSecondaryButton("Copy") { copyText(item.title) })
        }

        if (actions.childCount > 0) {
            card.addView(actions)
        }

        // Direction alignment wrapper: outgoing right-aligned, incoming left-aligned
        return LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = if (isSent) Gravity.END else Gravity.START
            val cardLp = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                if (isSent) leftMargin = dp(28) else rightMargin = dp(28)
                bottomMargin = dp(8)
            }
            addView(card, cardLp)
        }
    }

    private fun renderFilesAndSync() {
        // 3-pill segmented switcher matching HTML A3: Shared | Folder sync | Downloads
        val segTrack = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = cardDrawable(COL_SECONDARY, COL_BORDER, 14)
            setPadding(dp(4), dp(4), dp(4), dp(4))
        }
        for ((sub, label) in listOf(
            FilesSub.PHONE_FILES to "Shared",
            FilesSub.FOLDER_SYNC to "Folder sync",
            FilesSub.DOWNLOADS to "Downloads"
        )) {
            val active = filesSub == sub
            val segBtn = TextView(this).apply {
                text = label
                textSize = 12.5f
                setTypeface(null, if (active) Typeface.BOLD else Typeface.NORMAL)
                setTextColor(if (active) COL_TEXT_PRIMARY else COL_TEXT_MUTED)
                gravity = Gravity.CENTER
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                background = if (active) cardDrawable(COL_SURFACE, COL_BORDER, 10) else null
                setPadding(dp(8), dp(9), dp(8), dp(9))
                setOnClickListener {
                    filesSub = sub
                    forceRebuild = true
                    render()
                }
            }
            segTrack.addView(segBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        }
        contentContainer.addView(segTrack, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        when (filesSub) {
            FilesSub.PHONE_FILES -> renderPhoneFilesTab()
            FilesSub.FOLDER_SYNC -> renderFolderSyncTab()
            FilesSub.DOWNLOADS -> renderDownloadsTab()
        }
    }

    private fun renderPhoneFilesTab() {
        addSectionTitle("Shared folders")
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Grant your paired PC read access to selected folders only. You can revoke access anytime."
                textSize = 13f
                setTextColor(COL_TEXT_SECONDARY)
                setPadding(0, 0, 0, dp(10))
            })
            addView(makePrimaryButton("+ Choose folder") { launchTreePicker(null) })
        }

        val activeRoots = engine.saf.listRoots()
        val activeIds = activeRoots.map { it.id }.toSet()
        sessionRevokedRoots.removeAll { it.id in activeIds }

        if (activeRoots.isEmpty() && sessionRevokedRoots.isEmpty()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "No folders granted yet."
                    textSize = 13.5f
                    setTextColor(COL_TEXT_MUTED)
                })
            }
        } else {
            for (r in activeRoots) {
                makeCard {
                    val top = LinearLayout(this@SenderActivity).apply {
                        orientation = LinearLayout.HORIZONTAL
                        gravity = Gravity.CENTER_VERTICAL
                    }
                    top.addView(TextView(this@SenderActivity).apply {
                        text = r.name
                        textSize = 15.5f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_PRIMARY)
                    }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                    top.addView(makeBadge("Shared", COL_GREEN_BG, COL_GREEN_TEXT, COL_GREEN_ACCENT))
                    addView(top)
                    addView(TextView(this@SenderActivity).apply {
                        text = "Accessible to paired PC over local mTLS"
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(4), 0, dp(10))
                    })
                    addView(makeSecondaryButton(
                        label = "Revoke",
                        bg = COL_RED_BG,
                        stroke = Color.parseColor("#FECACA"),
                        fg = COL_RED_TEXT
                    ) {
                        engine.saf.revokeTree(r.id)
                        if (sessionRevokedRoots.none { it.id == r.id }) {
                            sessionRevokedRoots.add(r)
                        }
                        forceRebuild = true
                        render()
                    })
                }
            }
            for (r in sessionRevokedRoots) {
                makeCard {
                    val top = LinearLayout(this@SenderActivity).apply {
                        orientation = LinearLayout.HORIZONTAL
                        gravity = Gravity.CENTER_VERTICAL
                    }
                    top.addView(TextView(this@SenderActivity).apply {
                        text = r.name
                        textSize = 15.5f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_PRIMARY)
                    }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                    top.addView(makeBadge("Revoked", COL_AMBER_BG, COL_AMBER_TEXT, COL_AMBER_ACCENT))
                    addView(top)
                    addView(TextView(this@SenderActivity).apply {
                        text = "Access revoked. Grant again to share this folder with your paired PC."
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(4), 0, dp(10))
                    })
                    addView(makePrimaryButton("Grant") { launchTreePicker(r.uri) })
                }
            }
        }
    }

    private fun renderFolderSyncTab() {
        addSectionTitle("Folder sync")
        makeCard(bg = COL_BLUE_SOFT, stroke = COL_BLUE_BORDER) {
            addView(TextView(this@SenderActivity).apply {
                text = "Automatic sync is coming"
                textSize = 15f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
            })
            addView(TextView(this@SenderActivity).apply {
                text = "Select a granted phone folder, sync direction, and conflict rule to save your preferences here. The paired PC folder is chosen in NexRelay on Windows."
                textSize = 13f
                setTextColor(COL_TEXT_SECONDARY)
                setPadding(0, dp(4), 0, 0)
            })
        }

        val roots = engine.saf.listRoots()
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Phone folder sync preferences"
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
                textSize = 15.5f
            })
            if (roots.isEmpty()) {
                addView(TextView(this@SenderActivity).apply {
                    text = "Grant a folder under Shared first to select it here."
                    textSize = 13f
                    setTextColor(COL_TEXT_MUTED)
                    setPadding(0, dp(6), 0, dp(10))
                })
                addView(makeSecondaryButton("Go to Shared") {
                    filesSub = FilesSub.PHONE_FILES
                    forceRebuild = true
                    render()
                })
            } else {
                fun addFieldLabel(label: String) {
                    addView(TextView(this@SenderActivity).apply {
                        text = label
                        textSize = 12f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_SECONDARY)
                        setPadding(0, dp(10), 0, dp(4))
                    })
                }

                addFieldLabel("Phone folder")
                val rootSpinner = Spinner(this@SenderActivity).apply {
                    background = cardDrawable(COL_BG, COL_BORDER_INPUT, 10)
                    adapter = makeLightSpinnerAdapter(roots.map { it.name })
                }
                addView(rootSpinner)

                addFieldLabel("Direction")
                val dirs = listOf("Phone -> PC", "PC -> Phone", "Two-way")
                val dirSpinner = Spinner(this@SenderActivity).apply {
                    background = cardDrawable(COL_BG, COL_BORDER_INPUT, 10)
                    adapter = makeLightSpinnerAdapter(dirs)
                }
                addView(dirSpinner)

                addFieldLabel("Conflict policy")
                val policies = listOf("Keep newer", "Keep phone", "Keep PC", "Keep both")
                val policySpinner = Spinner(this@SenderActivity).apply {
                    background = cardDrawable(COL_BG, COL_BORDER_INPUT, 10)
                    adapter = makeLightSpinnerAdapter(policies)
                }
                addView(policySpinner)

                addView(TextView(this@SenderActivity).apply {
                    text = "The paired PC folder is chosen in NexRelay on Windows."
                    textSize = 12f
                    setTextColor(COL_TEXT_MUTED)
                    setPadding(0, dp(10), 0, dp(10))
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

        val pairs = engine.store.listSyncPairs()
        for (p in pairs) {
            makeCard {
                val pcNote = if (p.pcFolder.isBlank() || p.pcFolder == "Chosen on Windows PC") {
                    "The paired PC folder is chosen in NexRelay on Windows"
                } else {
                    p.pcFolder
                }
                val topRow = LinearLayout(this@SenderActivity).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                }
                topRow.addView(TextView(this@SenderActivity).apply {
                    text = "${p.phoneFolderName} · ${p.direction}"
                    textSize = 15f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                topRow.addView(
                    if (p.paused) makeBadge("Paused", COL_AMBER_BG, COL_AMBER_TEXT, COL_AMBER_ACCENT)
                    else makeBadge("Saved", COL_BLUE_SOFT, COL_BLUE, COL_BLUE_BORDER)
                )
                addView(topRow)
                addView(TextView(this@SenderActivity).apply {
                    text = "$pcNote\nConflicts: ${p.conflictPolicy}"
                    textSize = 12.5f
                    setTextColor(COL_TEXT_MUTED)
                    setPadding(0, dp(4), 0, dp(10))
                })
                val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                row.addView(makeSecondaryButton(if (p.paused) "Resume" else "Pause") {
                    engine.store.setSyncPairPaused(p.id, !p.paused)
                    forceRebuild = true
                    render()
                }, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    rightMargin = dp(8)
                })
                row.addView(makeSecondaryButton(
                    label = "Remove",
                    bg = COL_RED_BG,
                    stroke = Color.parseColor("#FECACA"),
                    fg = COL_RED_TEXT
                ) {
                    engine.store.deleteSyncPair(p.id)
                    forceRebuild = true
                    render()
                })
                addView(row)
            }
        }
    }

    private fun renderDownloadsTab() {
        addSectionTitle("Send download link")
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Send a download link to your paired PC, or open download links received from your PC in your browser."
                textSize = 13f
                setTextColor(COL_TEXT_SECONDARY)
                setPadding(0, 0, 0, dp(10))
            })

            val urlEdit = makeStyledInput(
                hintText = "URL (https://example.com/file.zip)",
                initialText = dlUrlDraft,
                minLinesCount = 1,
                bg = COL_BG
            ) { dlUrlDraft = it }
            val nameEdit = makeStyledInput(
                hintText = "Filename (optional)",
                initialText = dlNameDraft,
                minLinesCount = 1,
                bg = COL_BG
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

        val handoffs = engine.store.listDownloadHandoffs()
        addSectionTitle("Download handoffs")
        if (handoffs.isEmpty()) {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "No download handoffs yet."
                    textSize = 13f
                    setTextColor(COL_TEXT_MUTED)
                })
            }
        } else {
            for (d in handoffs) {
                makeCard {
                    addView(TextView(this@SenderActivity).apply {
                        text = d.filename ?: d.url
                        textSize = 14.5f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_PRIMARY)
                    })
                    val peer = peerDisplayName()
                    val dirLabel = if (d.direction == "sent") "To $peer" else "From $peer"
                    addView(TextView(this@SenderActivity).apply {
                        text = "$dirLabel · ${d.createdAt}\n${d.url}"
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(4), 0, dp(10))
                    })
                    val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                    row.addView(makeSecondaryButton(
                        label = "Open link",
                        bg = COL_BLUE_SOFT,
                        stroke = COL_BLUE_BORDER,
                        fg = COL_BLUE
                    ) { openValidatedLink(d.url) },
                        LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                            rightMargin = dp(8)
                        })
                    row.addView(makeSecondaryButton("Copy URL") { copyText(d.url) })
                    addView(row)
                }
            }
        }

        // Received files summary
        val receivedFiles = engine.store.listInbox().filter {
            it.direction == "received" && it.filePath != null && File(it.filePath).exists()
        }
        val totalReceivedBytes = receivedFiles.sumOf { it.sizeBytes ?: 0L }
        addSectionTitle("Received files")
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = if (receivedFiles.isEmpty()) {
                    "No received files stored locally yet."
                } else {
                    "${receivedFiles.size} file(s) received · ${engine.formatBytes(totalReceivedBytes)} total"
                }
                textSize = 13f
                setTypeface(null, if (receivedFiles.isNotEmpty()) Typeface.BOLD else Typeface.NORMAL)
                setTextColor(if (receivedFiles.isNotEmpty()) COL_TEXT_PRIMARY else COL_TEXT_MUTED)
            })
            if (receivedFiles.isNotEmpty()) {
                for (rf in receivedFiles.take(15)) {
                    val filePath = rf.filePath ?: continue
                    val itemRow = LinearLayout(this@SenderActivity).apply {
                        orientation = LinearLayout.VERTICAL
                        background = cardDrawable(COL_BG, COL_BORDER, 10)
                        setPadding(dp(10), dp(8), dp(10), dp(8))
                    }
                    itemRow.addView(TextView(this@SenderActivity).apply {
                        text = rf.title
                        textSize = 13.5f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_PRIMARY)
                        maxLines = 1
                        ellipsize = TextUtils.TruncateAt.END
                    })
                    val sizePart = rf.sizeBytes?.let { "${engine.formatBytes(it)} · " } ?: ""
                    itemRow.addView(TextView(this@SenderActivity).apply {
                        text = "$sizePart${rf.arrived}"
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(2), 0, dp(6))
                    })
                    val btnRow = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                    btnRow.addView(makeSecondaryButton("Open") { openLocalFile(filePath, rf.title) },
                        LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                            rightMargin = dp(8)
                        })
                    btnRow.addView(makeSecondaryButton("Save to Downloads") {
                        exportToDownloadsWithDialog(filePath, rf.title)
                    })
                    itemRow.addView(btnRow)
                    addView(itemRow, LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
                    ).apply { topMargin = dp(8) })
                }
            }
        }
    }

    private fun renderDevices() {
        val netInfo = NetworkStatus.inspect(this)
        val visual = resolveConnectionVisual()

        // Paired PC card
        if (engine.peerJson != null) {
            makeCard {
                val topRow = LinearLayout(this@SenderActivity).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                }
                topRow.addView(TextView(this@SenderActivity).apply {
                    text = peerDisplayName()
                    textSize = 18f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(8) })
                topRow.addView(makeBadge(visual.label, visual.bg, visual.text, visual.border))
                addView(topRow)

                addView(TextView(this@SenderActivity).apply {
                    text = engine.deviceStateLabel()
                    textSize = 13f
                    setTextColor(COL_TEXT_SECONDARY)
                    setPadding(0, dp(4), 0, dp(12))
                })

                val btnRow = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                btnRow.addView(makePrimaryButton("Check connection") { engine.probePeer() },
                    LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                        rightMargin = dp(8)
                    })
                btnRow.addView(makeSecondaryButton(
                    label = "Forget device",
                    bg = COL_RED_BG,
                    stroke = Color.parseColor("#FECACA"),
                    fg = COL_RED_TEXT
                ) {
                    lightAlertBuilder()
                        .setMessage("Forget ${peerDisplayName()}?")
                        .setNegativeButton("Cancel", null)
                        .setPositiveButton("Forget") { _, _ -> engine.forgetDevice() }
                        .show()
                })
                addView(btnRow)
            }
        } else {
            makeCard {
                addView(TextView(this@SenderActivity).apply {
                    text = "Pair once with your Windows PC"
                    textSize = 16.5f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                })
                addView(TextView(this@SenderActivity).apply {
                    text = "On Windows, open Devices → Add device → Show pairing QR, then scan it here."
                    textSize = 13f
                    setTextColor(COL_TEXT_SECONDARY)
                    setPadding(0, dp(4), 0, dp(12))
                })
                addView(makePrimaryButton("+ Add device (Scan pairing QR)") { launchQrScanner() })
            }
        }

        // Expandable Connection details card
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
                textSize = 15.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            toggleHeader.addView(makeSecondaryButton(if (connectionDetailsExpanded) "Hide" else "Show") {
                connectionDetailsExpanded = !connectionDetailsExpanded
                forceRebuild = true
                render()
            })
            addView(toggleHeader)

            if (connectionDetailsExpanded) {
                if (engine.peerJson != null) {
                    val transportStr = if (engine.reachableIp != null) {
                        NetworkStatus.classifyPeerTransport(this@SenderActivity, engine.reachableIp)
                    } else "—"
                    val ipStr = engine.reachableIp?.let { "$it:46272" } ?: "Not verified yet"
                    val rttStr = engine.reachableRttMs?.let { "${it} ms" } ?: "—"
                    val errStr = if (engine.probeError.isNotBlank()) "\nLast check: ${engine.probeError}" else ""
                    addView(TextView(this@SenderActivity).apply {
                        text = "Transport: $transportStr\nPeer IP: $ipStr\nRTT: $rttStr\nFingerprint:\n${engine.peerFingerprint}$errStr"
                        textSize = 12.5f
                        setTextColor(COL_TEXT_SECONDARY)
                        setPadding(0, dp(10), 0, dp(10))
                    })
                }

                addView(TextView(this@SenderActivity).apply {
                    text = "Phone IPv4s"
                    textSize = 13f
                    setTypeface(null, Typeface.BOLD)
                    setTextColor(COL_TEXT_PRIMARY)
                    setPadding(0, dp(4), 0, dp(2))
                })
                addView(TextView(this@SenderActivity).apply {
                    text = if (netInfo.ipv4Addresses.isEmpty()) {
                        "No active local IPv4 interface detected."
                    } else {
                        netInfo.ipv4Addresses.joinToString("\n")
                    }
                    textSize = 12.5f
                    setTextColor(COL_TEXT_SECONDARY)
                    setPadding(0, 0, 0, dp(10))
                })

                if (engine.peerJson != null) {
                    addView(TextView(this@SenderActivity).apply {
                        text = "Manual IPv4 fallback (Hotspot / LAN)"
                        textSize = 13f
                        setTypeface(null, Typeface.BOLD)
                        setTextColor(COL_TEXT_PRIMARY)
                    })
                    addView(TextView(this@SenderActivity).apply {
                        text = "Optional: if your hotspot blocks mDNS multicast, enter your PC's local IPv4 address."
                        textSize = 12f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(2), 0, dp(6))
                    })
                    val ipEdit = makeStyledInput(
                        hintText = "Auto (mDNS + last seen)",
                        initialText = manualIpDraft,
                        minLinesCount = 1,
                        bg = COL_BG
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

        // Clipboard preference + history card
        makeCard {
            val clipHeader = LinearLayout(this@SenderActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
            clipHeader.addView(TextView(this@SenderActivity).apply {
                text = "Clipboard"
                textSize = 15.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            clipHeader.addView(makeCompactChipButton(
                label = "Send clipboard",
                bg = COL_BLUE_SOFT,
                border = COL_BLUE_BORDER,
                fg = COL_BLUE
            ) { engine.sendClipboardNow() })
            addView(clipHeader)

            val toggle = makeStyledSwitch("Auto-sync copied text on LAN", engine.isSharedClipboardEnabled()) { checked ->
                engine.setSharedClipboardEnabled(checked)
            }
            toggle.setPadding(0, dp(12), 0, dp(6))
            addView(toggle)

            addView(TextView(this@SenderActivity).apply {
                text = "Shared clipboard is opt-in and off by default. Android 10+ restricts background clipboard reads, so automatic clipboard updates apply when NexRelay is in the foreground; tap Send clipboard anytime for instant manual sharing."
                textSize = 12f
                setTextColor(COL_TEXT_MUTED)
                setPadding(0, 0, 0, dp(10))
            })

            val entries = engine.store.listClipboard()
            val histHeader = LinearLayout(this@SenderActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background = topBorderSurfaceDrawable(COL_SURFACE, COL_BORDER)
                setPadding(0, dp(10), 0, dp(4))
                setOnClickListener {
                    clipboardHistoryExpanded = !clipboardHistoryExpanded
                    forceRebuild = true
                    render()
                }
            }
            histHeader.addView(TextView(this@SenderActivity).apply {
                text = "Clipboard history (${entries.size})"
                textSize = 13.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            histHeader.addView(makeCompactChipButton(if (clipboardHistoryExpanded) "Hide" else "Show") {
                clipboardHistoryExpanded = !clipboardHistoryExpanded
                forceRebuild = true
                render()
            })
            addView(histHeader)

            if (clipboardHistoryExpanded) {
                if (entries.isEmpty()) {
                    addView(TextView(this@SenderActivity).apply {
                        text = "No clipboard items sent or received yet."
                        textSize = 12.5f
                        setTextColor(COL_TEXT_MUTED)
                        setPadding(0, dp(6), 0, 0)
                    })
                } else {
                    for (e in entries.take(20)) {
                        val itemCard = LinearLayout(this@SenderActivity).apply {
                            orientation = LinearLayout.VERTICAL
                            background = cardDrawable(COL_BG, COL_BORDER, 10)
                            setPadding(dp(10), dp(8), dp(10), dp(8))
                        }
                        itemCard.addView(TextView(this@SenderActivity).apply {
                            text = e.text
                            textSize = 13.5f
                            setTextColor(COL_TEXT_PRIMARY)
                            maxLines = 4
                            ellipsize = TextUtils.TruncateAt.END
                        })
                        val peer = e.peerName.ifBlank { peerDisplayName() }
                        val dirText = if (e.direction == "sent") "To $peer" else "From $peer"
                        itemCard.addView(TextView(this@SenderActivity).apply {
                            text = "$dirText · ${e.createdAt}"
                            textSize = 11.5f
                            setTextColor(COL_TEXT_MUTED)
                            setPadding(0, dp(4), 0, dp(8))
                        })
                        val row = LinearLayout(this@SenderActivity).apply { orientation = LinearLayout.HORIZONTAL }
                        row.addView(makeSecondaryButton("Copy") { copyText(e.text) },
                            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                                rightMargin = dp(8)
                            })
                        row.addView(makeSecondaryButton(
                            label = "Send again",
                            bg = COL_BLUE_SOFT,
                            stroke = COL_BLUE_BORDER,
                            fg = COL_BLUE
                        ) { engine.sendTextItem("Clipboard", e.text) })
                        itemCard.addView(row)
                        addView(itemCard, LinearLayout.LayoutParams(
                            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
                        ).apply { topMargin = dp(8) })
                    }
                }
            }
        }

        // Remote connectivity card
        makeCard {
            addView(TextView(this@SenderActivity).apply {
                text = "Remote connectivity"
                textSize = 15.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(COL_TEXT_PRIMARY)
            })
            addView(makeBadge("Remote · Not configured (local-only offline mode)", COL_SECONDARY, COL_TEXT_SECONDARY, COL_BORDER),
                LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    topMargin = dp(6)
                    bottomMargin = dp(6)
                })
            addView(TextView(this@SenderActivity).apply {
                text = "Local transfers stay offline and cloud-free over hotspot or local Wi-Fi. Remote connectivity for separate networks is a planned mode."
                textSize = 12f
                setTextColor(COL_TEXT_MUTED)
            })
        }
    }

    private fun launchQrScanner() {
        val options = ScanOptions()
            .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            .setPrompt("Scan Add device QR on Windows")
            .setBeepEnabled(false)
        @Suppress("DEPRECATION")
        startActivityForResult(options.createScanIntent(this), REQ_SCAN_QR)
    }

    private fun launchTreePicker(initialUri: Uri?) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            if (initialUri != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                putExtra(DocumentsContract.EXTRA_INITIAL_URI, initialUri)
            }
        }
        @Suppress("DEPRECATION")
        startActivityForResult(intent, REQ_PICK_TREE)
    }

    private fun pickFiles() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        @Suppress("DEPRECATION")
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
                    lightAlertBuilder()
                        .setMessage("Open Devices → Add device on Windows and scan its pairing QR.")
                        .setPositiveButton("OK", null).show()
                    return
                }
                lightAlertBuilder()
                    .setMessage("Pair with the PC showing this QR?")
                    .setNegativeButton("Cancel", null)
                    .setPositiveButton("Pair") { _, _ ->
                        engine.pairWithInvitation(qr.removePrefix(PAIR_PREFIX)) { res ->
                            res.onFailure {
                                lightAlertBuilder()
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
                    pendingShareUris = uris
                    renderedShareUrisRef = null
                    tab = MainTab.WORKSPACE
                    forceRebuild = true
                    if (engine.peerJson != null) engine.probePeer()
                    render()
                }
            }
            REQ_PICK_TREE -> {
                val uri = data.data ?: return
                try {
                    engine.saf.grantTree(uri)
                    forceRebuild = true
                    render()
                } catch (e: Exception) {
                    lightAlertBuilder().setMessage(e.message).setPositiveButton("OK", null).show()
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

    private fun decodePreviewBitmap(uri: Uri, name: String, targetMaxPx: Int = 512): Bitmap? {
        return try {
            val mime = contentResolver.getType(uri) ?: ""
            if (!mime.startsWith("image/") && !guessMime(name).startsWith("image/")) return null
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            contentResolver.openInputStream(uri)?.use { stream ->
                BitmapFactory.decodeStream(stream, null, bounds)
            }
            val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
            var sample = 1
            while (maxDim > 0 && maxDim / sample > targetMaxPx) {
                sample *= 2
            }
            contentResolver.openInputStream(uri)?.use { stream ->
                val opts = BitmapFactory.Options().apply { inSampleSize = sample }
                BitmapFactory.decodeStream(stream, null, opts)
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun exportToDownloadsWithDialog(localPath: String, displayName: String) {
        try {
            val mime = guessMime(displayName)
            val msg = engine.store.exportToDownloads(localPath, displayName, mime)
            lightAlertBuilder().setMessage(msg).setPositiveButton("OK", null).show()
        } catch (e: Exception) {
            lightAlertBuilder().setMessage(e.message).setPositiveButton("OK", null).show()
        }
    }

    private fun copyText(text: String) {
        val cm = getSystemService(ClipboardManager::class.java)
        cm?.setPrimaryClip(ClipData.newPlainText("NexRelay", text))
        lightAlertBuilder().setMessage("Copied to clipboard.").setPositiveButton("OK", null).show()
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
            lightAlertBuilder().setMessage("No app available to open $displayName.").setPositiveButton("OK", null).show()
        } catch (e: Exception) {
            lightAlertBuilder().setMessage(e.message).setPositiveButton("OK", null).show()
        }
    }

    private fun openValidatedLink(url: String) {
        val trimmed = url.trim()
        if (!isHttpUrl(trimmed)) {
            lightAlertBuilder().setMessage("Only http:// or https:// links can be opened.").setPositiveButton("OK", null).show()
            return
        }
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(trimmed)))
        } catch (e: Exception) {
            lightAlertBuilder().setMessage(e.message).setPositiveButton("OK", null).show()
        }
    }

    private class FlowLayout(
        context: Context,
        private val hSpacing: Int,
        private val vSpacing: Int
    ) : ViewGroup(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val maxW = if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) {
                Int.MAX_VALUE
            } else {
                MeasureSpec.getSize(widthMeasureSpec) - paddingLeft - paddingRight
            }
            var x = 0
            var y = 0
            var rowH = 0
            var usedW = 0
            val childWSpec = MeasureSpec.makeMeasureSpec(maxW.coerceAtLeast(0), MeasureSpec.AT_MOST)
            val childHSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)

            for (i in 0 until childCount) {
                val child = getChildAt(i)
                if (child.visibility == GONE) continue
                child.measure(childWSpec, childHSpec)
                val cw = child.measuredWidth
                val ch = child.measuredHeight
                if (x > 0 && x + cw > maxW) {
                    usedW = maxOf(usedW, x - hSpacing)
                    x = 0
                    y += rowH + vSpacing
                    rowH = 0
                }
                x += cw + hSpacing
                rowH = maxOf(rowH, ch)
            }
            if (x > 0) usedW = maxOf(usedW, x - hSpacing)
            val totalW = resolveSize(usedW + paddingLeft + paddingRight, widthMeasureSpec)
            val totalH = resolveSize(y + rowH + paddingTop + paddingBottom, heightMeasureSpec)
            setMeasuredDimension(totalW, totalH)
        }

        override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
            val maxW = r - l - paddingLeft - paddingRight
            var x = paddingLeft
            var y = paddingTop
            var rowH = 0
            for (i in 0 until childCount) {
                val child = getChildAt(i)
                if (child.visibility == GONE) continue
                val cw = child.measuredWidth
                val ch = child.measuredHeight
                if (x > paddingLeft && x - paddingLeft + cw > maxW) {
                    x = paddingLeft
                    y += rowH + vSpacing
                    rowH = 0
                }
                child.layout(x, y, x + cw, y + ch)
                x += cw + hSpacing
                rowH = maxOf(rowH, ch)
            }
        }
    }

    private class NavIconDrawable(
        private val tab: MainTab,
        color: Int,
        private val sizePx: Int
    ) : Drawable() {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            this.color = color
            style = Paint.Style.STROKE
            strokeWidth = (sizePx / 11f).coerceAtLeast(2f)
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }

        override fun getIntrinsicWidth(): Int = sizePx
        override fun getIntrinsicHeight(): Int = sizePx

        override fun draw(canvas: Canvas) {
            val b = bounds
            val w = b.width().toFloat().takeIf { it > 0f } ?: sizePx.toFloat()
            val h = b.height().toFloat().takeIf { it > 0f } ?: sizePx.toFloat()
            val ox = b.left.toFloat()
            val oy = b.top.toFloat()
            fun sx(v: Float) = ox + v * w
            fun sy(v: Float) = oy + v * h

            when (tab) {
                MainTab.WORKSPACE -> {
                    val rect = RectF(sx(0.14f), sy(0.16f), sx(0.86f), sy(0.72f))
                    canvas.drawRoundRect(rect, w * 0.14f, h * 0.14f, paint)
                    canvas.drawLine(sx(0.28f), sy(0.38f), sx(0.72f), sy(0.38f), paint)
                    canvas.drawLine(sx(0.28f), sy(0.54f), sx(0.56f), sy(0.54f), paint)
                    canvas.drawLine(sx(0.28f), sy(0.72f), sx(0.24f), sy(0.86f), paint)
                    canvas.drawLine(sx(0.24f), sy(0.86f), sx(0.42f), sy(0.72f), paint)
                }
                MainTab.FILES -> {
                    val body = RectF(sx(0.12f), sy(0.28f), sx(0.88f), sy(0.82f))
                    canvas.drawRoundRect(body, w * 0.12f, h * 0.12f, paint)
                    canvas.drawLine(sx(0.14f), sy(0.28f), sx(0.22f), sy(0.18f), paint)
                    canvas.drawLine(sx(0.22f), sy(0.18f), sx(0.46f), sy(0.18f), paint)
                    canvas.drawLine(sx(0.46f), sy(0.18f), sx(0.54f), sy(0.28f), paint)
                }
                MainTab.DEVICES -> {
                    val screen = RectF(sx(0.12f), sy(0.20f), sx(0.68f), sy(0.66f))
                    canvas.drawRoundRect(screen, w * 0.08f, h * 0.08f, paint)
                    canvas.drawLine(sx(0.24f), sy(0.78f), sx(0.56f), sy(0.78f), paint)
                    canvas.drawLine(sx(0.40f), sy(0.66f), sx(0.40f), sy(0.78f), paint)
                    val phone = RectF(sx(0.60f), sy(0.36f), sx(0.88f), sy(0.84f))
                    canvas.drawRoundRect(phone, w * 0.08f, h * 0.08f, paint)
                }
            }
        }

        override fun setAlpha(alpha: Int) { paint.alpha = alpha }
        override fun setColorFilter(colorFilter: ColorFilter?) { paint.colorFilter = colorFilter }
        @Deprecated("Deprecated in Java")
        override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
    }
}
