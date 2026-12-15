package com.perry.app

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.AbsListView
import android.widget.BaseAdapter
import android.widget.FrameLayout
import android.widget.ListView

/**
 * `LazyVStack`: a row's render runs when the row becomes visible, and what it created is
 * released when the row leaves the screen.
 */
class PerryLazyList(context: Context) : ListView(context) {

    private inner class Row(val id: Long) : FrameLayout(context) {
        // A list that returns to its window asks for its rows again.
        override fun onDetachedFromWindow() {
            super.onDetachedFromWindow()
            release(this)
        }
    }

    /** The widget handle `lazyvstack.rs` knows this list by. */
    private var list = 0L
    private var count = 0
    private val rows = mutableSetOf<Row>()
    private var nextRow = 0L
    private var rowHeight = 0
    private var scrollEndKey = 0L

    private val source = object : BaseAdapter() {
        override fun getCount() = this@PerryLazyList.count
        override fun getItem(position: Int) = position
        override fun getItemId(position: Int) = position.toLong()
        // Rows are not recycled: each render builds its own widgets.
        override fun getItemViewType(position: Int) = ITEM_VIEW_TYPE_IGNORE
        override fun getView(position: Int, old: View?, parent: ViewGroup): View {
            val row = Row(++nextRow)
            row.layoutParams = AbsListView.LayoutParams(-1, rowHeight)
            rows.add(row)
            PerryBridge.nativeLazyRow(list, position, row.id)?.let {
                (it.parent as? ViewGroup)?.removeView(it)
                row.addView(it, FrameLayout.LayoutParams(-1, -1))
            }
            return row
        }
    }

    init {
        layoutParams = ViewGroup.LayoutParams(-1, -1)
        divider = null
        dividerHeight = 0
        selector = ColorDrawable(Color.TRANSPARENT)
        itemsCanFocus = true
        setRowHeight(0.0)
        adapter = source
        setOnScrollListener(object : OnScrollListener {
            override fun onScrollStateChanged(view: AbsListView, state: Int) {}
            override fun onScroll(view: AbsListView, first: Int, visible: Int, total: Int) {
                if (scrollEndKey == 0L || height == 0) return
                val below = rowHeight.toDouble() * count - offset() - height
                // Rows cannot be reloaded from inside the layout that reports the scroll.
                if (PerryBridge.nativeLazyScrolled(list, below, rowHeight.toDouble()))
                    post { PerryBridge.nativeInvokeCallback0(scrollEndKey) }
            }
        })
    }

    private fun release(row: Row) {
        if (rows.remove(row)) PerryBridge.nativeLazyRowGone(list, row.id)
    }

    override fun onMeasure(width: Int, height: Int) {
        // Under AT_MOST a ListView renders rows from 0 only to measure them.
        val fill = MeasureSpec.getMode(height) == MeasureSpec.AT_MOST
        super.onMeasure(
            width,
            if (fill) MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(height), MeasureSpec.EXACTLY)
            else height,
        )
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        super.onLayout(changed, l, t, r, b)
        // Measuring can ask for a row and drop it without ever attaching it.
        rows.filter { it.parent == null }.forEach(::release)
    }

    /** Height of every row in dp; 0 or less restores the default. */
    fun setRowHeight(dp: Double) {
        val height = if (dp > 0) dp else 44.0
        rowHeight = (height * resources.displayMetrics.density).toInt().coerceAtLeast(1)
        source.notifyDataSetChanged()
    }

    fun start(list: Long, count: Int) {
        this.list = list
        update(count)
    }

    fun update(count: Int) {
        this.count = count
        source.notifyDataSetChanged()
    }

    fun setScrollEndCallback(key: Long) {
        scrollEndKey = key
        requestLayout()
    }

    fun offset(): Double {
        val first = getChildAt(0) ?: return 0.0
        return firstVisiblePosition.toDouble() * rowHeight - first.top
    }

    /** The name `ScrollView` uses, so one native call scrolls either. */
    fun smoothScrollTo(x: Int, y: Int) {
        val top = y.coerceAtLeast(0)
        setSelectionFromTop(top / rowHeight, -(top % rowHeight))
    }
}
